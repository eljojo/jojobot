//! [`Folded`] — everything the memory verbs read, held in RAM above the store
//! (decision log 292).
//!
//! jojobot is one server instance and the only writer, so the claims State holds the
//! whole store and every read is answered from it. [`Folded`] wraps a [`Memory`]
//! and, once [`rebuild`](Folded::rebuild) has run, serves the reads from that State:
//! the listing and the rename history, the merge events, the declared types and
//! kinds, and for every thing its records, fields, ages and claim histories. The
//! fold holds no second copy of any of them. Every write goes to the store first and
//! the State holds it in the same step, so a caller who writes and reads sees the
//! write.
//!
//! Before the first `rebuild`, and after a refresh that failed, the fold is not
//! filled and every read goes to the store underneath: slower and still correct.
//!
//! ⚠️ **This is only correct with exactly one writer in the process.** The State
//! is filled from writes THIS `Folded` observed; a row changed by anything else
//! — another worker, a restored backup, a migration tool, a person running SQL
//! by hand — leaves it silently wrong, and nothing here would notice. jojobot
//! runs one application worker against its store today, which is the whole
//! reason this is authoritative rather than a guess. Add a second writer and
//! this assumption breaks first.

pub mod claims_view;
pub mod mail;
pub mod sessions;
mod uncertain;

use crate::writer::owned;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use jiff::civil::Date;

use jojobot_domain::memory::{
    Archived, ClaimWrite, Entity, EntityId, EntityKind, EntityPatch, Fact, FactAddress, FactId,
    FactPatch, FieldAges, FieldBacking, FieldWrite, FormerHandle, Guarded, Landed, Memory,
    MemoryError, Merge, NewEntity, NewFact, Retraction, WriteSummary,
    search::{self, DocScan},
    types::{self, DeclaredType},
};

/// A [`Memory`] whose reads the claims State answers.
///
/// Every write verb forwards to the store underneath, and the State holds it in the
/// same step. Once the fold is filled, every read that reads stored rows is
/// answered from the State. Two reads forward to the layer beneath and read no row at
/// all. Before the first fill, and after a refresh that failed, every read
/// goes to the store.
#[derive(Clone)]
pub struct Folded {
    writer: crate::writer::Writer,
    inner: Arc<dyn Memory>,
    /// **Set once a [`rebuild`](Folded::rebuild) has filled the fold**, and dropped by a
    /// refresh that failed; `None` sends every read to the store. The fold holds no copy
    /// of what the claims State answers: this is the mark that the State is the answer.
    filled: Arc<AtomicBool>,
    /// Set by the first `rebuild`, whether or not its fill succeeded. A fill that
    /// failed, or a refresh that failed, leaves no image, and this is what tells
    /// the next write to fill it again.
    wanted: Arc<AtomicBool>,
    /// **Set while the boot's repair passes write, before the claims import.** The
    /// log holds no State then, so a refresh after such a write reads the store, as
    /// every refresh did. TEMPORARY(9.3.10), architect #f9 item 3, rule 682: the
    /// import's own boot keeps the flag, and both modes go with `DoltMemory`.
    before_the_import: Arc<AtomicBool>,
    /// **How many times the image has changed**, bumped under the same lock
    /// that installs the change, so a reader that sees a number sees at least the
    /// state it counts. It is the change signal search reads ([`write_summary`]),
    /// answered from memory.
    ///
    /// [`write_summary`]: Memory::write_summary
    generation: Arc<AtomicU64>,
    /// **Set when a renewal the heartbeat home holds could not be read into the State**,
    /// so the next fill reads the home again. A fill reads nothing from the store, so
    /// the boot lays the renewals over the State with [`load_leases`](Folded::load_leases)
    /// and only a read that failed asks the fill to.
    leases_stale: Arc<AtomicBool>,
    /// **How reads of roles retry the load of the renewals** while the home is down.
    lease_retry: Arc<LeaseRetry>,
}

/// **How a read of a role retries the lease load**: one reload at a time, and none
/// within the backoff after one failed. A recovery of any kind (a retry, a fill)
/// clears the failure, so a staleness that comes later is tried at once.
struct LeaseRetry {
    one_at_a_time: tokio::sync::Mutex<()>,
    failed_at: std::sync::Mutex<Option<std::time::Instant>>,
    backoff_ms: AtomicU64,
}

impl Default for LeaseRetry {
    fn default() -> Self {
        LeaseRetry {
            one_at_a_time: tokio::sync::Mutex::new(()),
            failed_at: std::sync::Mutex::new(None),
            backoff_ms: AtomicU64::new(200),
        }
    }
}

/// **Why a refresh got no answer from the claims State.**
enum Unseen {
    /// The fold holds no State: the store beneath keeps none and the writer holds no
    /// seam.
    Missing,
    /// The State is held but cannot be trusted: its seam is behind the log, read an
    /// unreadable member, or holds no import.
    Untrusted,
}

impl Folded {
    /// Wrap a store with **no image**. Nothing is read yet — the image is
    /// filled by [`rebuild`](Folded::rebuild), separately, so a store that is
    /// not reachable yet cannot stop the wrap itself from succeeding. Every
    /// read answers correctly before a rebuild: it goes to the store.
    pub fn new(inner: Arc<dyn Memory>) -> Self {
        Folded {
            writer: crate::writer::Writer::default(),
            inner,
            filled: Arc::new(AtomicBool::new(false)),
            leases_stale: Arc::new(AtomicBool::new(false)),
            lease_retry: Arc::new(LeaseRetry::default()),
            wanted: Arc::new(AtomicBool::new(false)),
            before_the_import: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// **The reads of memory over the State this fold answers from**: the State of the
    /// store beneath when it lends one, else the shared writer's ledgers once open,
    /// behind the gate that holds every read while the rail is uncertain and the fold
    /// unfilled. The lender looks the ledgers up on each lend, so a handle made before
    /// they open answers once they do.
    pub fn reads(&self) -> jojobot_domain::log::claims::Reads {
        struct Lent(Folded);
        impl jojobot_domain::log::claims::ClaimsLender for Lent {
            fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
                match (self.0.inner.claims_lender(), self.0.writer.seam()) {
                    (Some(lender), _) => lender.lend(read),
                    (None, Some(seam)) => seam.lend(read),
                    (None, None) => false,
                }
            }
        }
        let gated = self.clone();
        let stale = self.clone();
        let reloaded = self.clone();
        jojobot_domain::log::claims::Reads::new(
            Arc::new(Lent(self.clone())),
            Arc::new(move || gated.readable()),
        )
        // **A State without the renewals the heartbeat home holds serves every role at
        // the moment of its claim**, so only a read of a role is held for it: it
        // retries the load, answers once the load succeeds and fails while it does
        // not (rule 130). Every other read answers.
        .with_leases(jojobot_domain::log::claims::LeaseGate::new(
            Arc::new(move || stale.leases_stale.load(Ordering::SeqCst)),
            Arc::new(move || {
                let fold = reloaded.clone();
                Box::pin(async move {
                    // A read inside a writer job joins that job and shares nothing:
                    // waiting here on a reload queued behind the job would never end.
                    if fold.writer.inside() {
                        return fold.load_leases().await;
                    }
                    // **One reload at a time, and none right after a failure**: reads
                    // that arrive while the home is down share the answer of the one
                    // that asked it, and queue no writer job of their own.
                    let retry = fold.lease_retry.clone();
                    let _one = retry.one_at_a_time.lock().await;
                    if !fold.leases_stale.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    let backoff =
                        std::time::Duration::from_millis(retry.backoff_ms.load(Ordering::SeqCst));
                    let failed_at = *retry.failed_at.lock().expect("never poisoned");
                    if failed_at.is_some_and(|at| at.elapsed() < backoff) {
                        return Err(MemoryError::Store(
                            "the heartbeat home could not be read into the State".into(),
                        ));
                    }
                    fold.load_leases().await
                })
            }),
        ))
    }

    /// Say whether the boot's repair passes are writing, before the claims import
    /// has filled the State: a refresh after a write then reads the store. Set once
    /// the fold is filled and cleared once the import is done.
    pub fn before_the_import(&self, yes: bool) {
        self.before_the_import.store(yes, Ordering::SeqCst);
    }

    /// **Run `read` on the claims State**: the State of the store beneath, which a
    /// fake keeps and lends, else the seam of the shared writer, once it holds one.
    /// When there is no answer, [`Unseen`] says why. A caller never turns either
    /// reason into a read of the store.
    fn claims<T>(
        &self,
        read: impl FnOnce(&jojobot_domain::log::claims::State) -> T,
    ) -> Result<T, Unseen> {
        use jojobot_domain::log::claims::ClaimsLender;
        let mut read = Some(read);
        let mut out = None;
        let mut take = |state: &jojobot_domain::log::claims::State| {
            if let Some(read) = read.take() {
                out = Some(read(state));
            }
        };
        let answered = match (self.inner.claims_lender(), self.writer.seam()) {
            (Some(lender), _) => lender.lend(&mut take),
            (None, Some(seam)) => seam.lend(&mut take),
            (None, None) => return Err(Unseen::Missing),
        };
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(Unseen::Untrusted),
        }
    }

    /// **The failure of a refresh that has no State to read**, which leaves the fold
    /// unfilled as any failed refresh does. A fold with no State is a mistake of
    /// construction and is loud under test; a State that cannot be trusted after
    /// an uncertain write is the fenced recovery's, which fills the fold again.
    fn without_state(unseen: Unseen) -> MemoryError {
        match unseen {
            Unseen::Missing => {
                if cfg!(test) {
                    panic!("a fold was refreshed after a write and holds no claims state");
                }
                MemoryError::Store(
                    "the fold holds no claims state to refresh from, so its image is dropped"
                        .into(),
                )
            }
            Unseen::Untrusted => MemoryError::Store(
                "the claims state cannot be trusted after an uncertain write, so the image \
                 is dropped and the fenced recovery refills it"
                    .into(),
            ),
        }
    }

    /// Share the serving process's writer with every other rail.
    pub fn with_writer(mut self, writer: crate::writer::Writer) -> Self {
        self.writer = writer;
        self
    }

    /// The owner the other serving rails must use too.
    pub fn writer(&self) -> crate::writer::Writer {
        self.writer.clone()
    }

    /// Fill the fold — the boot path: mark the fold filled, so reads answer from the
    /// claims State. Returns how many things the claims State lists, or none while it
    /// holds no State.
    pub async fn rebuild(&self) -> Result<usize, MemoryError> {
        let this = self.clone();
        self.writer
            .run(async move {
                if this.writer.rail_uncertain("memory") {
                    return Err(MemoryError::Store(
                        "the rail is uncertain; rebuild requires its fence".into(),
                    ));
                }
                // **Wanted from the first attempt, whether or not it succeeds**: a fill that
                // failed leaves the fold unfilled, and the next write fills it again.
                this.wanted.store(true, Ordering::SeqCst);
                this.fill().await
            })
            .await
    }

    /// **Lay the renewals the heartbeat home holds over the State**, as the boot does once
    /// the State holds the log. A renewal is no event (rule 743), so a State built from
    /// the log serves every role at the moment of its claim until this runs. A read of
    /// the home that fails leaves the fold unfilled, so every read goes to the store,
    /// which lays the home over the claim, and the next fill reads the home again.
    pub async fn load_leases(&self) -> Result<(), MemoryError> {
        let this = self.clone();
        self.writer
            .run(async move { this.load_leases_in_the_job().await })
            .await
    }

    async fn load_leases_in_the_job(&self) -> Result<(), MemoryError> {
        match crate::writer::sql::reading(Box::pin(self.inner.lease_renewals(None))).await {
            Ok(renewals) => {
                let _ = self.claims(|state| {
                    state.load_leases(renewals.iter().map(|r| {
                        (
                            r.key.as_str(),
                            r.role.as_str(),
                            r.moment.as_str(),
                            r.kept_at,
                            r.changed_at,
                        )
                    }))
                });
                self.leases_stale.store(false, Ordering::SeqCst);
                *self.lease_retry.failed_at.lock().expect("never poisoned") = None;
                Ok(())
            }
            Err(unread) => {
                self.leases_stale.store(true, Ordering::SeqCst);
                // The failure is recorded where the load runs, under the writer, so a fill
                // that succeeds cannot be overwritten by a reader that saw it fail.
                *self.lease_retry.failed_at.lock().expect("never poisoned") =
                    Some(std::time::Instant::now());
                self.filled.store(false, Ordering::SeqCst);
                self.generation.fetch_add(1, Ordering::SeqCst);
                Err(unread)
            }
        }
    }

    /// The fill behind [`rebuild`](Folded::rebuild), for a caller that already runs in
    /// the writer task. It reads nothing from the store, unless a read of the heartbeat
    /// home failed and its renewals are still owed to the State.
    async fn fill(&self) -> Result<usize, MemoryError> {
        if self.leases_stale.load(Ordering::SeqCst) {
            self.load_leases_in_the_job().await?;
        }
        let held = self.claims(|state| state.listing().len()).unwrap_or(0);
        self.filled.store(true, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.publish_things(Vec::new(), true);
        Ok(held)
    }

    /// **The set of kinds every admission asks**, while the fold holds an image;
    /// `None` sends the read to the store.
    fn held_kind_set(&self) -> Option<jojobot_domain::memory::kinds::KindSet> {
        self.held_kinds()
            .map(jojobot_domain::memory::kinds::KindSet::new)
    }

    /// **The kinds the claims State holds an object for**, while the fold holds an
    /// image. `None` sends the read to the store: no image, no State to read, or a
    /// State the boot's reconcile has not filled with kinds yet.
    fn held_kinds(&self) -> Option<Vec<(String, types::Origin)>> {
        self.held()?;
        let kinds = self.claims(|state| state.declared_kinds()).ok()?;
        (!kinds.is_empty()).then_some(kinds)
    }

    /// **A renewal is no event**, so the State is told of it here, from the moment
    /// the heartbeat home kept (rule 743). A read that cannot reach the home is an
    /// error and not a skip: the State would go on serving the lease as it was
    /// before the renewal, and a lapsed lease lets a rival take a live role.
    async fn tell_the_state_of_a_renewal(&self, role: &EntityId) -> Result<(), MemoryError> {
        match self.inner.lease_renewals(Some(role)).await {
            Ok(kept) => {
                if let Some(kept) = kept.first() {
                    let _ = self.claims(|state| {
                        state.note_lease(
                            kept.role.as_str(),
                            &kept.moment,
                            kept.kept_at,
                            kept.changed_at,
                        )
                    });
                }
                Ok(())
            }
            Err(unread) => {
                // **The fold is left unfilled**, as a refresh that cannot follow the
                // State leaves it: every read goes to the store, which holds the
                // renewal, and the next write fills the fold again with the renewals
                // laid over it.
                self.leases_stale.store(true, Ordering::SeqCst);
                self.filled.store(false, Ordering::SeqCst);
                self.generation.fetch_add(1, Ordering::SeqCst);
                Err(unread)
            }
        }
    }

    /// Answer when the fold is filled; `None` sends the read to the store.
    fn held(&self) -> Option<()> {
        self.filled.load(Ordering::SeqCst).then_some(())
    }

    /// Follow a write that touched only `handle`. The State holds the write, so
    /// nothing is read again: the refresh checks that the State can still be had.
    async fn refresh(&self, handle: &EntityId) -> Result<(), MemoryError> {
        self.refresh_listing(handle, true).await
    }

    /// [`refresh`](Self::refresh) for a write that cannot have changed any
    /// thing's own row: a claim written, edited or taken back. The listing is
    /// not read again, so the cost of such a write does not grow with the number
    /// of things.
    async fn refresh_claims(&self, handle: &EntityId) -> Result<(), MemoryError> {
        self.refresh_listing(handle, false).await
    }

    /// [`refresh_listing_inner`](Self::refresh_listing_inner), then the change
    /// is published, whatever the image did: a subscriber reads the thing from
    /// the State, which answers from the store when the image could not follow.
    async fn refresh_listing(&self, handle: &EntityId, relist: bool) -> Result<(), MemoryError> {
        let done = Box::pin(self.refresh_listing_inner(handle, relist)).await;
        self.publish_things(vec![handle.clone()], false);
        done
    }

    /// Tell the writer that these things changed. The generation is the State's
    /// change count now, when an image holds it.
    fn publish_things(&self, touched: Vec<EntityId>, names_changed: bool) {
        let generation = self
            .held()
            .map(|()| self.generation.load(Ordering::SeqCst))
            .filter(|_| !touched.is_empty());
        self.writer.publish(crate::writer::publish::Change::Things {
            touched,
            names_changed,
            generation,
        });
    }

    async fn refresh_listing_inner(
        &self,
        handle: &EntityId,
        relist: bool,
    ) -> Result<(), MemoryError> {
        if !self.wanted.load(Ordering::SeqCst) {
            return Ok(());
        }
        if self.held().is_none() {
            return self.fill().await.map(|_| ());
        }
        // **Nothing is read again**: the claims State holds the write, and the listing, the
        // rename history and a thing's document are read from it when a read asks. What a
        // refresh checks is that the State can still be had: one that cannot fails the
        // refresh ([`Folded::without_state`]) and leaves the fold unfilled, so every read
        // goes to the store. **A record the build supplies is no decline**: the State holds it
        // under its supply identity and the layer over the fold lays the shipped half on top.
        let before_the_import = self.before_the_import.load(Ordering::SeqCst);
        if !before_the_import
            && (relist || !self.is_supplied_only(handle))
            && let Err(unseen) = self.claims(|_| ())
        {
            self.filled.store(false, Ordering::SeqCst);
            self.generation.fetch_add(1, Ordering::SeqCst);
            return Err(Self::without_state(unseen));
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    /// Keep the last published image until an uncertain write's rail has been
    /// fenced and reloaded through its boot loader.
    async fn scoped<T>(
        &self,
        write: impl std::future::Future<Output = Result<T, MemoryError>>,
    ) -> Result<T, MemoryError> {
        // With no image to count the write in, a subscriber compares the store's
        // own signal from before the write with the one it holds.
        if self.held().is_none()
            && let Ok(Some(began)) = self.inner.write_summary().await
        {
            self.writer
                .publish(crate::writer::publish::Change::Began(began));
        }
        self.load_owed_leases().await?;
        crate::writer::recovery::guarded(&self.writer, "memory", write, || self.fill()).await
    }

    /// **A write decides over the State, so the renewals it is owed are in it first.**
    /// A renewal whose read of the home failed left the State at the moment of the
    /// claim, and a rival's claim decided on that would take a live role. Boxed so the
    /// load adds no size to the future of every write that calls [`Self::scoped`].
    fn load_owed_leases(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), MemoryError>> + Send + '_>>
    {
        Box::pin(async move {
            if self.leases_stale.load(Ordering::SeqCst) {
                self.load_leases_in_the_job().await?;
            }
            Ok(())
        })
    }

    /// **Where an address went when its thing was merged away**, followed through a
    /// survivor merged later, from the claims State: the thing a spelling names, folded
    /// or not, and the merge events. `None` when the fold is not filled or holds no State;
    /// `Some(Ok(None))` when no event moved the address.
    fn moved_by_state(
        &self,
        address: &FactAddress,
    ) -> Option<Result<Option<FactAddress>, jojobot_domain::memory::claim_walk::MergeLoop>> {
        use jojobot_domain::memory::claim_walk::{MergeLoop, follow_claim, moves_in};
        self.held()?;
        self.claims(|state| {
            let Some(home) = state.own_handle_named(&address.home) else {
                return Ok(None);
            };
            let events = state.merge_events(None);
            let moved =
                follow_claim::<_, MergeLoop>(home, address.local.clone(), moves_in(&events))?;
            Ok(moved.map(|(survivor, now)| FactAddress::new(survivor, now)))
        })
        .ok()
    }

    /// **A rename or a merge moves a handle, and nothing is read again**: the claims
    /// State holds the write. The index is told the things the write names and the things
    /// that point at them, worked out from the State's records.
    async fn followed(&self, named: [&EntityId; 2]) -> Result<(), MemoryError> {
        if !self.wanted.load(Ordering::SeqCst) {
            self.publish_things(Vec::new(), true);
            return Ok(());
        }
        if self.held().is_none() {
            return self.fill().await.map(|_| ());
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        let mut touched: Vec<EntityId> = named.iter().map(|id| (*id).clone()).collect();
        for id in named {
            if let Ok(holders) = self.claims(|state| state.holders_of(id)) {
                for holder in holders {
                    if !touched.contains(&holder) {
                        touched.push(holder);
                    }
                }
            }
        }
        self.publish_things(touched, true);
        Ok(())
    }

    /// A write that has no [`Landed`] to carry its own answer, whose image could
    /// not follow it. The write stands; the image is gone, so every read goes to
    /// the store until the next write fills it again.
    fn follow(verb: &str, followed: Result<(), MemoryError>) {
        if let Err(error) = followed {
            tracing::warn!(
                verb,
                %error,
                "the in-memory image could not follow a write, so reads go to the store until \
                 the next write fills it again"
            );
        }
    }
    /// **What stands on a claim, read from the claims State** in the domain's one
    /// claim order. The kind of the address is checked against the store's own
    /// kinds, as every read of the image is. With no image, or no State to read,
    /// the store answers.
    async fn built_on_here(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        let Some(_held) = self.held_kind_set() else {
            return self.inner.built_on(source).await;
        };
        jojobot_domain::memory::validate_read_subject(&source.home)?;
        match self.claims(|state| state.built_on(source)) {
            Ok(facts) => Ok(facts),
            Err(_) => {
                self.unheld()?;
                self.inner.built_on(source).await
            }
        }
    }

    /// **One thing's read from the claims State**, the thing a spelling answers to:
    /// the handle it wears now, one it wore, or a number under a collection. `None`
    /// sends the read to the store, which answers it as it always did: no image or
    /// no State, a spelling nothing answers to, or a thing a merge loop damaged.
    fn stated<T>(
        &self,
        id: &EntityId,
        read: impl FnOnce(&jojobot_domain::log::claims::State, &Entity, &[DeclaredType]) -> Option<T>,
    ) -> Option<T> {
        self.held()?;
        self.claims(|state| {
            // **A number under a collection names its member**: the State holds the
            // numbering, so no read of a number goes to the store's rows.
            let entity = state.stored_entity_named(id).or_else(|| {
                jojobot_domain::memory::numbered::numbered_handle(id)
                    .and_then(|_| state.resolved_entity(id))
            })?;
            let object = state.stored_object_named(&entity.id)?;
            if state.reads_from_the_store(object) {
                return None;
            }
            read(state, &entity, &state.declared_types_shared())
        })
        .ok()
        .flatten()
    }

    /// **A thing's document as the claims State serves it**, including a folded
    /// row's forwarding stub. A spelling with no document of its own gets
    /// `Some(None)`; a declined thing gets `None` (see [`stated`](Folded::stated)).
    fn scan_from_state(&self, entity: &EntityId) -> Option<Option<DocScan>> {
        self.stated(entity, |state, _, declared| {
            Some(state.document_scan_named(entity, declared))
        })
    }

    /// **One piece of a thing's history, worked out from the claims State at read
    /// time**: the State builds that piece and no other part of the document.
    /// `None` under the same declines as [`stated`](Folded::stated).
    fn part_of<T>(
        &self,
        id: &EntityId,
        pick: impl FnOnce(
            &jojobot_domain::log::claims::State,
            &jojobot_domain::log::ObjectId,
            &[DeclaredType],
        ) -> T,
    ) -> Option<T> {
        self.stated(id, |state, found, declared| {
            let object = state.stored_object_named(&found.id)?;
            Some(pick(state, object, declared))
        })
    }

    /// **The writes of the claim at `address`, or the miss the port gives**: none
    /// is no record, because a claim that stands has at least one write. `None`
    /// when the State cannot say.
    fn chain_of(&self, address: &FactAddress) -> Option<Result<Vec<ClaimWrite>, MemoryError>> {
        self.stated(&address.home, |state, found, declared| {
            if let Some(error) = jojobot_domain::memory::already_merged(&address.home, found) {
                let canonical = FactAddress::new(found.id.clone(), address.local.clone());
                let object = state.stored_object_named(&found.id)?;
                if let Some(chain) = state.unmapped_chains_of(object).remove(&canonical) {
                    return Some(Ok(chain));
                }
                return Some(Err(error));
            }
            let object = state.stored_object_named(&found.id)?;
            if let Some(chain) = state.claim_chain_of(object, &address.local)
                && !chain.is_empty()
            {
                return Some(Ok(chain));
            }
            let scan = state.document_scan(object, declared)?;
            Some(Err(MemoryError::UnknownFact {
                attempted: address.to_string(),
                nearest: scan.facts.iter().map(|f| f.address().to_string()).collect(),
            }))
        })
    }

    /// **The miss of a read of a spelling nothing answers to**, made from the
    /// claims State, so a miss reaches no store either. `None` when the spelling
    /// answers to a thing, or there is no image or State to say it does not.
    fn missed(&self, id: &EntityId) -> Option<MemoryError> {
        self.held()?;
        self.claims(|state| {
            state
                .resolved_entity(id)
                .is_none()
                .then(|| state.unknown_entity(id))
        })
        .ok()
        .flatten()
    }

    /// **Whether the handle names a record the build supplies that no stored row
    /// wears**: the State resolves it to an object under a supply identity, which
    /// holds no document in the image.
    fn is_supplied_only(&self, handle: &EntityId) -> bool {
        self.claims(|state| {
            state.resolve(&handle.0).is_some_and(|object| {
                object
                    .0
                    .starts_with(jojobot_domain::log::claims::import::SUPPLY_PREFIX)
            })
        })
        .unwrap_or(false)
    }

    fn readable(&self) -> Result<(), MemoryError> {
        if self.writer.rail_uncertain("memory") && !self.filled.load(Ordering::SeqCst) {
            self.unheld()?;
        }
        Ok(())
    }

    fn unheld(&self) -> Result<(), MemoryError> {
        if self.writer.rail_uncertain("memory") {
            return Err(MemoryError::Store(
                "the uncertain rail has no published image".into(),
            ));
        }
        Ok(())
    }
}

/// **The write already landed; only the re-read after it failed.** Every
/// write method below reaches for this instead of propagating `source`
/// straight through `?`, which would tell the caller the write itself had
/// failed — false, since `landed` is only ever built from what the inner
/// store already returned as written.
fn fold_behind(landed: Landed, source: MemoryError) -> MemoryError {
    MemoryError::FoldBehind {
        landed,
        behind: search::Behind::Stale,
        source: Box::new(source),
    }
}

/// **The fold as a store a layer can wrap by value.** The layer that supplies what
/// the build ships takes its store by value, and the caller keeps its own `Arc` for
/// boot work such as the fold's `rebuild`, so every call goes through to the same
/// fold.
pub struct SharedFold(pub Arc<Folded>);

// TEMPORARY(9.3.6) `deploy-9-3-8`: a forwarder of the `Memory` port, which rule 682 removes at 9.3.8.
/// **The fold follows a write that went through the log path.** The verbs of the log path
/// never pass the fold's own write methods, so this is what the fold's refresh does after
/// them: check that the State can still be had, count the change, and publish the things
/// the write touched, which is what makes the search index read them again. A write that
/// moved a handle also publishes the things that hold either name.
#[async_trait]
impl jojobot_domain::log::claims::AfterAppend for Folded {
    async fn landed(&self, landed: &jojobot_domain::log::claims::Landed) {
        if !self.wanted.load(Ordering::SeqCst) {
            self.publish_things(Vec::new(), true);
            return;
        }
        if self.held().is_none() {
            let _ = self.fill().await;
            return;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        // **A State that cannot be had leaves the fold unfilled**, so every read goes to the
        // store; the change is published all the same, as the refresh does.
        if self.claims(|_| ()).is_err() {
            self.filled.store(false, Ordering::SeqCst);
            self.publish_things(landed.touched.clone(), landed.names_changed);
            return;
        }
        let mut touched = landed.touched.clone();
        if landed.names_changed {
            for id in &landed.touched {
                if let Ok(holders) = self.claims(|state| state.holders_of(id)) {
                    for holder in holders {
                        if !touched.contains(&holder) {
                            touched.push(holder);
                        }
                    }
                }
            }
        }
        self.publish_things(touched, landed.names_changed);
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = 0)]
impl Memory for SharedFold {}

#[async_trait]
impl Memory for Folded {
    fn image_field(&self, entity: &EntityId, key: &str) -> Option<Option<String>> {
        self.held()?;
        self.claims(|state| {
            let found = state.stored_entity_named(entity)?;
            if found.merged_into.is_some() {
                return Some(None);
            }
            let object = state.resolve(&found.id.0)?;
            if state.in_merge_damage(object) {
                return None;
            }
            Some(
                state
                    .fields(object, &state.declared_types_shared())
                    .get(key)
                    .cloned(),
            )
        })
        .ok()
        .flatten()
    }

    async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        owned!(self, this, [], this.add_entity(new).await);
        self.scoped(async {
            let made = self.inner.add_entity(new).await?;
            if let Guarded::Written(entity) = &made {
                Folded::follow("add_entity", self.refresh(&entity.id).await);
            }
            Ok(made)
        })
        .await
    }

    /// **A creation that writes its first claim refreshes the image for the new
    /// thing, as a capture does.** Forwarded and not left to the port's default,
    /// which refuses.
    async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        owned!(
            self,
            this,
            [],
            this.add_entity_with_first_claim(new, first).await
        );
        self.scoped(Box::pin(async {
            match self.inner.add_entity_with_first_claim(new, first).await? {
                Guarded::Written((entity, fact)) => match self.refresh(&fact.home).await {
                    Ok(()) => Ok(Guarded::Written((entity, fact))),
                    Err(source) => Err(fold_behind(
                        Landed::Creation(Box::new((entity, fact))),
                        source,
                    )),
                },
                blocked => Ok(blocked),
            }
        }))
        .await
    }

    /// **An app's event refreshes the image for the event it made, as a creation
    /// does.** A repeat or a conflict wrote nothing and refreshes nothing.
    async fn record_app_event(
        &self,
        event: jojobot_domain::app::AppEvent,
    ) -> Result<jojobot_domain::app::AppOutcome, MemoryError> {
        owned!(self, this, [], this.record_app_event(event).await);
        use jojobot_domain::app::AppOutcome;
        self.scoped(async {
            match self.inner.record_app_event(event).await? {
                AppOutcome::Landed(landed) => match *landed {
                    Guarded::Written((entity, fact)) => match self.refresh(&fact.home).await {
                        Ok(()) => Ok(AppOutcome::Landed(Box::new(Guarded::Written((
                            entity, fact,
                        ))))),
                        Err(source) => Err(fold_behind(
                            Landed::Creation(Box::new((entity, fact))),
                            source,
                        )),
                    },
                    blocked => Ok(AppOutcome::Landed(Box::new(blocked))),
                },
                other => Ok(other),
            }
        })
        .await
    }

    /// **An edit that writes a claim refreshes the image for the thing, as a
    /// capture does.** Forwarded and not left to the port's default, which
    /// refuses.
    async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        owned!(
            self,
            this,
            [handle = handle.clone()],
            this.update_entity_with_claim(&handle, patch, claim).await
        );
        self.scoped(Box::pin(async {
            match self
                .inner
                .update_entity_with_claim(handle, patch, claim)
                .await?
            {
                Guarded::Written((entity, fact)) => match self.refresh(&fact.home).await {
                    Ok(()) => Ok(Guarded::Written((entity, fact))),
                    Err(source) => Err(fold_behind(
                        Landed::Creation(Box::new((entity, fact))),
                        source,
                    )),
                },
                blocked => Ok(blocked),
            }
        }))
        .await
    }

    async fn list_entities(&self, kind: Option<EntityKind>) -> Result<Vec<Entity>, MemoryError> {
        self.readable()?;
        if self.held().is_some() {
            match self.claims(|state| state.listing()) {
                Ok(listing) => {
                    return Ok(listing
                        .into_iter()
                        .filter(|entity| kind.is_none_or(|kind| entity.kind == kind))
                        .collect());
                }
                Err(_) => self.unheld()?,
            }
        }
        self.inner.list_entities(kind).await
    }

    async fn former_handles(&self) -> Result<Vec<FormerHandle>, MemoryError> {
        self.readable()?;
        if self.held().is_none() {
            return self.inner.former_handles().await;
        }
        // **The rename history and the handles the held numbers make are read from the
        // State when a read asks and stored nowhere**, so a number that moves takes its
        // handle with it.
        let derived = self.claims(|state| {
            let mut former: Vec<FormerHandle> = state
                .former_handles()
                .into_iter()
                .filter(|f| jojobot_domain::memory::numbered::numbered_handle(&f.former).is_none())
                .collect();
            let listing = state.listing();
            let declared = state.declared_types_shared();
            let fields: std::collections::BTreeMap<_, _> = listing
                .iter()
                .filter_map(|entity| {
                    let object = state.resolve(&entity.id.0)?;
                    Some((entity.id.clone(), state.fields(object, &declared)))
                })
                .collect();
            if fields
                .values()
                .any(|held| held.contains_key(jojobot_domain::memory::numbered::NUMBERS_BY))
            {
                former.extend(jojobot_domain::memory::numbered::derived_formers(
                    &listing, &fields,
                ));
            }
            former
        });
        match derived {
            Ok(former) => Ok(former),
            Err(_) => {
                self.unheld()?;
                self.inner.former_handles().await
            }
        }
    }

    async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        owned!(
            self,
            this,
            [handle = handle.clone()],
            this.update_entity(&handle, patch).await
        );
        self.scoped(async {
            let edited = self.inner.update_entity(handle, patch).await?;
            if let Guarded::Written(entity) = &edited {
                Folded::follow("update_entity", self.refresh(&entity.id).await);
            }
            Ok(edited)
        })
        .await
    }

    /// **A rename reads again the things whose documents spell the old handle.**
    /// The handle a thing answers to, the parent of each thing under it, and every
    /// record, field and mention that names it are all served under the handle it
    /// wears now, so every document that spells the old handle is read again, and
    /// no other.
    async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: jojobot_domain::memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        owned!(
            self,
            this,
            [
                from = from.clone(),
                to = to.clone(),
                owned_token = resemblance.token.map(str::to_string),
                owned_reason = resemblance.reason.map(str::to_string),
                session = session.map(str::to_string)
            ],
            this.rename_entity(
                &from,
                &to,
                parent,
                date,
                jojobot_domain::memory::Override::new(
                    owned_token.as_deref(),
                    owned_reason.as_deref(),
                ),
                session.as_deref(),
            )
            .await
        );
        self.scoped(async {
            let renamed = self
                .inner
                .rename_entity(from, to, parent, date, resemblance, session)
                .await?;
            if let Guarded::Written(entity) = &renamed {
                let followed = self.followed([from, &entity.id]).await;
                // **A fold that could not follow still tells the index which
                // things the rename touched**, so it re-reads them itself.
                if followed.is_err() {
                    self.publish_things(vec![from.clone(), entity.id.clone()], true);
                }
                Folded::follow("rename_entity", followed);
            }
            Ok(renamed)
        })
        .await
    }

    async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        owned!(
            self,
            this,
            [
                id = id.clone(),
                reason = reason.to_string(),
                session = session.map(str::to_string)
            ],
            this.archive_entity(&id, &reason, session.as_deref()).await
        );
        self.scoped(async {
            let archived = self.inner.archive_entity(id, reason, session).await?;
            Folded::follow("archive_entity", self.refresh(&archived.id).await);
            Ok(archived)
        })
        .await
    }

    async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&jojobot_domain::memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        owned!(
            self,
            this,
            [
                id = id.clone(),
                history = history.cloned(),
                session = session.map(str::to_string)
            ],
            this.restore_entity(&id, history.as_ref(), session.as_deref())
                .await
        );
        self.scoped(async {
            let restored = self.inner.restore_entity(id, history, session).await?;
            Folded::follow("restore_entity", self.refresh(&restored.0.id).await);
            Ok(restored)
        })
        .await
    }

    async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        owned!(
            self,
            this,
            [],
            this.capture_many(facts, continuation_of).await
        );
        self.scoped(async {
            match self.inner.capture_many(facts, continuation_of).await? {
                Guarded::Written(facts) => {
                    let homes: std::collections::BTreeSet<_> =
                        facts.iter().map(|fact| fact.home.clone()).collect();
                    for home in homes {
                        if let Err(source) = self.refresh_claims(&home).await {
                            return Err(fold_behind(Landed::Facts(facts), source));
                        }
                    }
                    Ok(Guarded::Written(facts))
                }
                blocked => Ok(blocked),
            }
        })
        .await
    }

    async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        owned!(self, this, [], this.capture(fact).await);
        self.scoped(async {
            match self.inner.capture(fact).await? {
                Guarded::Written(fact) => match self.refresh_claims(&fact.home).await {
                    Ok(()) => Ok(Guarded::Written(fact)),
                    Err(source) => Err(fold_behind(Landed::Fact(Box::new(fact)), source)),
                },
                blocked => Ok(blocked),
            }
        })
        .await
    }

    /// **The companion claim of an edit of a record the build supplies**, written
    /// as a capture is: the store takes it, and the thing it is about is refreshed
    /// from the State. The layer over the fold answers the edit with its own
    /// entity and chooses nothing here.
    async fn capture_companion(&self, claim: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        owned!(self, this, [], this.capture_companion(claim).await);
        self.scoped(async {
            match self.inner.capture_companion(claim).await? {
                Guarded::Written(fact) => match self.refresh_claims(&fact.home).await {
                    Ok(()) => Ok(Guarded::Written(fact)),
                    Err(source) => Err(fold_behind(Landed::Fact(Box::new(fact)), source)),
                },
                blocked => Ok(blocked),
            }
        })
        .await
    }

    async fn recall(&self, subject: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.readable()?;
        let stated = self.stated(subject, |state, entity, declared| {
            if entity.merged_into.is_some() {
                return Some(Vec::new());
            }
            let object = state.resolve(&entity.id.0)?;
            Some(state.document_scan(object, declared)?.facts)
        });
        match stated {
            Some(facts) => Ok(facts),
            None => match self.missed(subject) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.recall(subject).await
                }
            },
        }
    }

    /// **Answered from the claims State**, with each stored link forwarded through
    /// the merges as the store forwards it.
    async fn history(&self, entity: &EntityId, key: &str) -> Result<Vec<FieldWrite>, MemoryError> {
        self.readable()?;
        match self.part_of(entity, |state, object, _| state.key_history(object, key)) {
            Some(writes) => Ok(writes),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.history(entity, key).await
                }
            },
        }
    }

    async fn merge_events(
        &self,
        entity: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::memory::MergeEvent>, MemoryError> {
        self.readable()?;
        if self.held().is_none() {
            return self.inner.merge_events(entity).await;
        }
        let read = self.claims(|state| match entity {
            Some(spelling) => state.merge_events_of(spelling),
            None => state.merge_events(None),
        });
        match read {
            Ok(events) => Ok(events),
            Err(_) => {
                self.unheld()?;
                self.inner.merge_events(entity).await
            }
        }
    }

    async fn moved_address(
        &self,
        address: &FactAddress,
    ) -> Result<Option<FactAddress>, MemoryError> {
        self.readable()?;
        match self.moved_by_state(address) {
            Some(answer) => Ok(answer?),
            None => {
                self.unheld()?;
                self.inner.moved_address(address).await
            }
        }
    }

    /// **Answered from the State**; no read goes to the store.
    async fn unmapped_claims(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<jojobot_domain::memory::unmapped::UnmappedClaim>, MemoryError> {
        self.readable()?;
        let stated = self.stated(entity, |state, found, _declared| {
            if found.id != *entity || found.merged_into.is_some() {
                return Some(Vec::new());
            }
            let object = state.resolve(&found.id.0)?;
            Some(state.unmapped_claims_of(object))
        });
        match stated {
            Some(unmapped) => Ok(unmapped),
            None if self.missed(entity).is_some() => Ok(Vec::new()),
            None => {
                self.unheld()?;
                self.inner.unmapped_claims(entity).await
            }
        }
    }

    /// **The writes of a claim, answered from the claims State.**
    async fn claim_history(&self, address: &FactAddress) -> Result<Vec<ClaimWrite>, MemoryError> {
        self.readable()?;
        let moved = match self.moved_by_state(address) {
            Some(answer) => answer?,
            None => None,
        };
        if let Some(answer) = self.chain_of(moved.as_ref().unwrap_or(address)) {
            return answer;
        }
        // **A claim a merge left under the folded thing's key** is no claim of the
        // folded thing's own now: the survivor names it, and its writes are built for
        // that claim alone.
        if self.held().is_some()
            && let Ok(Some(chain)) = self.claims(|state| {
                let object = state.resolve(&address.home.0)?;
                state.unmapped_chains_of(object).remove(address)
            })
        {
            return Ok(chain);
        }
        if let Some(unknown) = self.missed(&address.home) {
            return Err(unknown);
        }
        self.unheld()?;
        self.inner.claim_history(address).await
    }

    /// **Answered from the claims State**: the versions of one thing's own row,
    /// including the version a merge appends when it moves a child.
    async fn entity_history(
        &self,
        entity: &EntityId,
    ) -> Result<Vec<jojobot_domain::memory::EntityVersion>, MemoryError> {
        self.readable()?;
        match self.part_of(entity, |state, object, _| state.entity_versions_of(object)) {
            Some(versions) => Ok(versions),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.entity_history(entity).await
                }
            },
        }
    }

    async fn keys_kept_off_the_thing(
        &self,
        address: &FactAddress,
    ) -> Result<std::collections::BTreeSet<String>, MemoryError> {
        self.readable()?;
        match self.part_of(&address.home, |state, object, _| {
            state.keys_kept_off(object, &address.local)
        }) {
            Some(kept) => Ok(kept),
            None => match self.missed(&address.home) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.keys_kept_off_the_thing(address).await
                }
            },
        }
    }

    async fn key_trails(
        &self,
        entity: &EntityId,
    ) -> Result<jojobot_domain::memory::KeyTrails, MemoryError> {
        self.readable()?;
        match self.part_of(entity, |state, object, _| state.key_trails_served(object)) {
            Some(trails) => Ok(trails),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.key_trails(entity).await
                }
            },
        }
    }

    async fn claim_histories(
        &self,
        entity: &EntityId,
    ) -> Result<HashMap<FactId, Vec<ClaimWrite>>, MemoryError> {
        self.readable()?;
        match self.part_of(entity, |state, object, _| state.claim_chains_of(object)) {
            Some(histories) => Ok(histories),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.claim_histories(entity).await
                }
            },
        }
    }

    async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        owned!(
            self,
            this,
            [address = address.clone(), caller = caller.clone()],
            this.update_fact(&address, patch, &caller).await
        );
        let renewed = jojobot_domain::memory::is_a_plain_renewal(&patch);
        self.scoped(async {
            match self.inner.update_fact(address, patch, caller).await? {
                Guarded::Written(fact) => {
                    let told = if renewed {
                        self.tell_the_state_of_a_renewal(&fact.home).await
                    } else {
                        Ok(())
                    };
                    let refreshed = match told {
                        Ok(()) => self.refresh_claims(&fact.home).await,
                        // **No refresh follows a renewal the State was not told of**: it
                        // would fill the fold again from the home that cannot be read.
                        Err(unread) => {
                            self.publish_things(vec![fact.home.clone()], false);
                            Err(unread)
                        }
                    };
                    match refreshed {
                        Ok(()) => Ok(Guarded::Written(fact)),
                        Err(source) => Err(fold_behind(Landed::Fact(Box::new(fact)), source)),
                    }
                }
                blocked => Ok(blocked),
            }
        })
        .await
    }

    async fn fields(&self, entity: &EntityId) -> Result<BTreeMap<String, String>, MemoryError> {
        self.readable()?;
        let stated = self.stated(entity, |state, found, declared| {
            if found.merged_into.is_some() {
                return Some(BTreeMap::new());
            }
            let object = state.resolve(&found.id.0)?;
            Some(state.fields_served(object, declared))
        });
        match stated {
            Some(fields) => Ok(fields),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.fields(entity).await
                }
            },
        }
    }

    async fn field_ages(&self, entity: &EntityId) -> Result<FieldAges, MemoryError> {
        self.readable()?;
        match self.part_of(entity, |state, object, declared| {
            state.field_ages_of(object, declared)
        }) {
            Some(ages) => Ok(ages),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.field_ages(entity).await
                }
            },
        }
    }

    async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        owned!(
            self,
            this,
            [
                address = address.clone(),
                reason = reason.map(str::to_string),
                caller = caller.clone(),
                session = session.map(str::to_string)
            ],
            this.retract(
                &address,
                reason.as_deref(),
                date,
                &caller,
                session.as_deref(),
            )
            .await
        );
        self.scoped(async {
            let taken_back = self
                .inner
                .retract(address, reason, date, caller, session)
                .await?;
            match self.refresh_claims(&taken_back.retracted.home).await {
                Ok(()) => Ok(taken_back),
                Err(source) => Err(fold_behind(
                    Landed::Retraction(Box::new(taken_back)),
                    source,
                )),
            }
        })
        .await
    }

    /// **An edit that writes a claim refreshes the image for the thing, as an edit
    /// does.** Forwarded and not left to the port's default, which refuses.
    async fn update_fact_with_claim(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        claim: NewFact,
    ) -> Result<Guarded<(Fact, Fact)>, MemoryError> {
        owned!(
            self,
            this,
            [address = address.clone(), caller = caller.clone()],
            this.update_fact_with_claim(&address, patch, &caller, claim)
                .await
        );
        self.scoped(Box::pin(async {
            match self
                .inner
                .update_fact_with_claim(address, patch, caller, claim)
                .await?
            {
                Guarded::Written((edited, fact)) => match self.refresh_claims(&edited.home).await {
                    Ok(()) => Ok(Guarded::Written((edited, fact))),
                    Err(source) => Err(fold_behind(Landed::Fact(Box::new(edited)), source)),
                },
                blocked => Ok(blocked),
            }
        }))
        .await
    }

    /// **A retraction that writes a claim refreshes the image for the thing, as a
    /// retraction does.** Forwarded and not left to the port's default, which
    /// refuses.
    async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        owned!(
            self,
            this,
            [
                address = address.clone(),
                reason = reason.map(str::to_string),
                caller = caller.clone(),
                session = session.map(str::to_string)
            ],
            this.retract_with_claim(
                &address,
                reason.as_deref(),
                date,
                &caller,
                session.as_deref(),
                claim,
            )
            .await
        );
        self.scoped(Box::pin(async {
            match self
                .inner
                .retract_with_claim(address, reason, date, caller, session, claim)
                .await?
            {
                Guarded::Written((taken_back, fact)) => {
                    match self.refresh_claims(&taken_back.retracted.home).await {
                        Ok(()) => Ok(Guarded::Written((taken_back, fact))),
                        Err(source) => Err(fold_behind(
                            Landed::Retraction(Box::new(taken_back)),
                            source,
                        )),
                    }
                }
                blocked => Ok(blocked),
            }
        }))
        .await
    }

    /// **The documents that spell either handle are read again.** The folded
    /// thing's claims are served from the survivor (see [`Memory::merge`]), and
    /// every record that named the folded thing now reads as naming the survivor,
    /// so the two ends and every holder in between are read again, and no other
    /// document.
    async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        owned!(
            self,
            this,
            [
                folded = folded.clone(),
                survivor = survivor.clone(),
                reason = reason.map(str::to_string),
                caller = caller.clone(),
                session = session.map(str::to_string)
            ],
            this.merge(
                &folded,
                &survivor,
                reason.as_deref(),
                date,
                &caller,
                session.as_deref(),
            )
            .await
        );
        self.scoped(async {
            let done = self
                .inner
                .merge(folded, survivor, reason, date, caller, session)
                .await?;
            match self.followed([folded, survivor]).await {
                Ok(()) => Ok(done),
                Err(source) => {
                    // The index re-reads both things itself when the fold could
                    // not follow the merge.
                    self.publish_things(vec![folded.clone(), survivor.clone()], true);
                    Err(fold_behind(Landed::Merge(Box::new(done)), source))
                }
            }
        })
        .await
    }

    async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        owned!(
            self,
            this,
            [
                entity = entity.clone(),
                prose = prose.to_string(),
                session = session.map(str::to_string)
            ],
            this.set_prose(&entity, &prose, session.as_deref()).await
        );
        self.scoped(async {
            let stored = self.inner.set_prose(entity, prose, session).await?;
            Folded::follow("set_prose", self.refresh(entity).await);
            Ok(stored)
        })
        .await
    }

    async fn scan(&self) -> Result<Vec<DocScan>, MemoryError> {
        self.readable()?;
        // **Each listed thing's document is its own scan**, built from the State
        // and not held; a thing the State declines is read from the store, as its
        // own scan reads it. **The loss is that a scan which lists such a thing is
        // refused whole while the rail is uncertain**, since the one read for it may
        // not cross the rail (pinned by
        // `a_scan_listing_a_declined_thing_is_refused_whole_while_the_rail_is_uncertain`).
        let listed = match self.held() {
            Some(()) => match self.claims(|state| state.listing()) {
                Ok(listed) => Some(listed),
                Err(_) => {
                    self.unheld()?;
                    None
                }
            },
            None => None,
        };
        let Some(listed) = listed else {
            return self.inner.scan().await;
        };
        // **Most things declined: one read of the store for the lot.** Before the
        // ledgers open the State declines every thing, and a read of the store for
        // each made a boot last minutes. A read of the whole store costs about one
        // read of a thing a row (measured over a real store), so it is cheaper than
        // reading each declined thing only when nearly all of them are declined;
        // with a few declined roles each is read on its
        // own, and a row the State serves is never read from the store.
        let slots: Vec<Result<Option<DocScan>, &EntityId>> = listed
            .iter()
            .map(|entity| match self.scan_from_state(&entity.id) {
                Some(doc) => Ok(doc),
                None if self.missed(&entity.id).is_some() => Ok(None),
                None => Err(&entity.id),
            })
            .collect();
        let declined = slots.iter().filter(|slot| slot.is_err()).count();
        let started = std::time::Instant::now();
        // **A whole read that fails reads nothing**: it builds every document, one the
        // State serves included, so an unreadable row elsewhere in the store would
        // otherwise fail a scan that needs only the declined things. Each of those is
        // then read on its own, and only an unreadable declined thing fails the scan.
        let mut from_store = HashMap::new();
        if declined * 6 > slots.len() * 5 {
            self.unheld()?;
            match self.inner.scan().await {
                Ok(whole) => {
                    from_store = whole
                        .into_iter()
                        .filter_map(|doc| {
                            let id = doc.entity.as_ref()?.id.clone();
                            Some((id, doc))
                        })
                        .collect();
                }
                Err(error) => tracing::warn!(
                    %error,
                    declined,
                    "A WHOLE READ OF THE STORE FAILED for a scan, so each declined thing is read \
                     on its own, which costs a read of the store for each."
                ),
            }
        }
        let mut scanned = Vec::with_capacity(slots.len());
        for slot in slots {
            let doc = match slot {
                Ok(doc) => doc,
                Err(id) => match from_store.remove(id) {
                    Some(doc) => Some(doc),
                    None => self.scan_entity(id).await?,
                },
            };
            scanned.extend(doc);
        }
        if declined > 0 {
            tracing::info!(
                listed = scanned.len(),
                declined,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "fold scan: the things the State declines were read from the store"
            );
        }
        Ok(scanned)
    }

    async fn scan_entity(&self, entity: &EntityId) -> Result<Option<DocScan>, MemoryError> {
        self.readable()?;
        let stated = self.scan_from_state(entity);
        match stated {
            Some(doc) => Ok(doc),
            None if self.missed(entity).is_some() => Ok(None),
            None => {
                self.unheld()?;
                self.inner.scan_entity(entity).await
            }
        }
    }

    /// **The change signal, answered from memory.** The number of times the
    /// image has changed stands in for the counts and the hashes of the tables:
    /// jojobot is the only writer, so every change to what a read answers goes
    /// through the image. A row changed past this process is seen after a
    /// restart, as the image itself is. With no image held the store answers.
    /// **The entities a set of texts names, answered from the claims State by key.**
    /// The readable gate and the State's lender apply to the shared reader.
    async fn names(
        &self,
        wanted: &jojobot_domain::memory::Wanted,
    ) -> Result<Option<jojobot_domain::memory::Names>, MemoryError> {
        self.readable()?;
        let lender = self
            .inner
            .claims_lender()
            .or_else(|| self.writer.claims_lender())
            .ok_or_else(|| {
                MemoryError::Store("the claims State is unavailable for mentions".into())
            })?;
        jojobot_domain::log::claims::Reads::new(lender, Arc::new(|| Ok(())))
            .names(wanted)
            .await
    }

    async fn write_summary(&self) -> Result<Option<WriteSummary>, MemoryError> {
        self.readable()?;
        let held = self
            .held()
            .map(|()| self.generation.load(Ordering::SeqCst) as i64);
        match held {
            Some(changes) => Ok(Some(WriteSummary {
                entities: (changes, None),
                facts: (changes, None),
                entity_hash: None,
                fact_hash: None,
            })),
            None => self.inner.write_summary().await,
        }
    }

    /// **What the build ships under a thing, read from the State**: a value in the
    /// write that equals the build's default is named. Before the first fill the
    /// layer beneath answers.
    async fn echoed_defaults(
        &self,
        entity: &EntityId,
        fields: &BTreeMap<String, String>,
    ) -> Vec<String> {
        match self.claims(|state| state.echoed_defaults(entity.as_str(), fields)) {
            Ok(echoed) => echoed,
            Err(_) => self.inner.echoed_defaults(entity, fields).await,
        }
    }

    /// **Held as the store answered it.** A left-over default here would be
    /// served in production over the store's own read.
    async fn backing(
        &self,
        entity: &EntityId,
    ) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        self.readable()?;
        let stated = self.stated(entity, |state, found, declared| {
            if found.merged_into.is_some() {
                return Some(BTreeMap::new());
            }
            let object = state.resolve(&found.id.0)?;
            Some(state.backing(object, declared))
        });
        match stated {
            Some(backing) => Ok(backing),
            None => match self.missed(entity) {
                Some(unknown) => Err(unknown),
                None => {
                    self.unheld()?;
                    self.inner.backing(entity).await
                }
            },
        }
    }

    /// **Selected on the pointer in memory**, not by reading every record.
    async fn built_on(&self, source: &FactAddress) -> Result<Vec<Fact>, MemoryError> {
        self.readable()?;
        // An address on a thing merged away is moved first, when the merge kept
        // an event.
        match self.moved_by_state(source) {
            Some(Err(looped)) => return Err(looped.into()),
            Some(Ok(Some(moved))) => {
                return self.built_on_here(&moved).await;
            }
            _ => {}
        }
        self.built_on_here(source).await
    }

    /// **Selected on what a record's fields name, from the claims State**, not by
    /// reading every record. The kind of the target is checked against the store's
    /// own kinds. With no image, or no State to read, the store answers.
    async fn referring_to(&self, target: &EntityId) -> Result<Vec<Fact>, MemoryError> {
        self.readable()?;
        let Some(_held) = self.held_kind_set() else {
            return self.inner.referring_to(target).await;
        };
        jojobot_domain::memory::validate_read_subject(target)?;
        match self.claims(|state| state.referring(target)) {
            Ok(mine) => Ok(mine),
            Err(_) => self.inner.referring_to(target).await,
        }
    }

    /// **The State is the inner store's when it lends one, else the shared writer's
    /// ledgers**, once open: the one [`Folded::claims`] reads. The lend is not gated;
    /// [`Folded::reads`] is the handle that is.
    fn claims_lender(&self) -> Option<Arc<dyn jojobot_domain::log::claims::ClaimsLender>> {
        self.inner
            .claims_lender()
            .or_else(|| self.writer.claims_lender())
    }
    /// **Straight through**: the heartbeat home is the inner store's.
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        self.inner.lease_renewals(only).await
    }
    /// **Answered from the claims State**, which holds each bot's records with
    /// their edges. The store's own check inside a ceiling write is its own and
    /// does not pass here.
    async fn thought_writers(&self, thread: &EntityId) -> Result<Vec<EntityId>, MemoryError> {
        self.readable()?;
        let Some(_held) = self.held_kind_set() else {
            return self.inner.thought_writers(thread).await;
        };
        jojobot_domain::memory::validate_read_subject(thread)?;
        match self.claims(|state| state.thought_writers(thread)) {
            Ok(writers) => Ok(writers),
            Err(_) => {
                self.unheld()?;
                self.inner.thought_writers(thread).await
            }
        }
    }

    /// **Answered from the State**, which keeps what each key holds by value.
    async fn keys_holding(
        &self,
        key: &str,
        test: &jojobot_domain::memory::filter::Test,
        kind: Option<EntityKind>,
    ) -> Result<Vec<EntityId>, MemoryError> {
        self.readable()?;
        if self.held().is_none() {
            return self.inner.keys_holding(key, test, kind).await;
        }
        match self.claims(|state| {
            (
                state.keys_holding(key, test, kind),
                state.declined_among(kind),
            )
        }) {
            Ok((mut held, declined)) => {
                // **A thing the State declines is read from the store**, by the one
                // predicate every read of the fold shares: a thing a merge loop damaged,
                // which only the store answers. Each is read through the fields the fold
                // serves for it, which come from the store and refuse while the rail is
                // uncertain. The State answers for every other thing.
                if !declined.is_empty() {
                    let leaf = jojobot_domain::memory::filter::Filter::leaf(
                        Some(key.trim()),
                        test.clone(),
                    );
                    held.retain(|id| !declined.contains(id));
                    for id in declined {
                        if leaf.holds(&self.fields(&id).await?) {
                            held.push(id);
                        }
                    }
                    held.sort();
                }
                Ok(held)
            }
            Err(_) => {
                self.unheld()?;
                self.inner.keys_holding(key, test, kind).await
            }
        }
    }

    /// **Answered from the State**, which keeps the values of a date or a number
    /// key in order.
    async fn ordered_first_k(
        &self,
        key: &str,
        holds: types::ValueType,
        direction: jojobot_domain::memory::filter::Direction,
        kind: Option<EntityKind>,
        among: Option<&[EntityId]>,
        k: usize,
    ) -> Result<jojobot_domain::memory::holders::OrderedHead, MemoryError> {
        self.readable()?;
        let inner = || {
            self.inner
                .ordered_first_k(key, holds, direction, kind, among, k)
        };
        if self.held().is_none() {
            return inner().await;
        }
        match self.claims(|state| state.ordered_first_k(key, holds, direction, kind, among, k)) {
            Ok(head) => Ok(head),
            Err(_) => inner().await,
        }
    }

    /// **A declaration can change how EVERY entity's existing writes fold**
    /// — `newest` against a counter — so there is no one handle to refresh
    /// the way a capture refreshes its own home. The kinds are read again. The
    /// write already landed; only the re-read is what this can fail to report.
    async fn declare_type(
        &self,
        declared: DeclaredType,
        by_session: Option<&str>,
    ) -> Result<DeclaredType, MemoryError> {
        owned!(
            self,
            this,
            [by_session = by_session.map(str::to_string)],
            this.declare_type(declared, by_session.as_deref()).await
        );
        self.scoped(async {
            // **A declaration the State already holds, word for word, changes no
            // read.** A boot declares every type the build ships, so on a store that
            // has them each of those must not move the generation.
            let held_already = self
                .claims(|state| state.declared_types_shared().contains(&declared))
                .unwrap_or(false);
            let written = self.inner.declare_type(declared, by_session).await?;
            // **A declaration reads nothing of the store**: the claims State holds
            // the types and builds what a thing holds under them when a read asks.
            if !held_already {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
            Ok(written)
        })
        .await
    }

    async fn declared_types(&self) -> Result<Vec<DeclaredType>, MemoryError> {
        Ok(self.declared_types_shared().await?.as_ref().clone())
    }

    /// **The declarations in force, from the claims State's own shared list**, which a
    /// declaration rebuilds and a read only clones the pointer of: the declarations
    /// have one home in memory. With no image, or no State to read, the store
    /// answers.
    async fn declared_types_shared(
        &self,
    ) -> Result<std::sync::Arc<Vec<DeclaredType>>, MemoryError> {
        self.readable()?;
        if self.held().is_some()
            && let Ok(declared) = self.claims(|state| state.declared_types_shared())
        {
            return Ok(declared);
        }
        Ok(std::sync::Arc::new(self.inner.declared_types().await?))
    }

    async fn displaced_type(&self, name: &str) -> Result<Option<types::Displaced>, MemoryError> {
        self.unheld()?;
        self.inner.displaced_type(name).await
    }

    /// **The same reason [`declare_type`](Self::declare_type) reloads rather than
    /// refreshes**: a kind's keys fold exactly like a declared type's, over
    /// every entity that answers to it.
    async fn declare_kind(
        &self,
        token: &str,
        origin: types::Origin,
        fields: Vec<types::Field>,
    ) -> Result<bool, MemoryError> {
        owned!(
            self,
            this,
            [token = token.to_string()],
            this.declare_kind(&token, origin, fields).await
        );
        self.scoped(async {
            let changed = self.inner.declare_kind(token, origin, fields).await?;
            // The change signal moves when the kinds do; the State holds the kind object.
            if changed {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
            Ok(changed)
        })
        .await
    }

    async fn declared_kinds(&self) -> Result<Vec<(String, types::Origin)>, MemoryError> {
        self.readable()?;
        match self.held_kinds() {
            Some(kinds) => Ok(kinds),
            None => self.inner.declared_kinds().await,
        }
    }

    /// **Taking a kind back changes folding too**: a key that summed while
    /// the kind held it falls back to newest-write-wins once reclaimed, for
    /// every entity that answered to it.
    async fn reclaim_kind(&self, token: &str) -> Result<(), MemoryError> {
        owned!(
            self,
            this,
            [token = token.to_string()],
            this.reclaim_kind(&token).await
        );
        self.scoped(async {
            self.inner.reclaim_kind(token).await?;
            self.generation.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod built_on_order_tests;
#[cfg(test)]
mod counting_scan;
#[cfg(test)]
mod from_state_tests;
#[cfg(test)]
mod kind_tests;
#[cfg(test)]
mod landed_tests;
#[cfg(test)]
mod reads_differential_tests;
#[cfg(test)]
mod refresh_from_state_tests;
#[cfg(test)]
mod state_lists_tests;
#[cfg(test)]
mod uncertain_serving_tests;

#[cfg(test)]
mod tests;
