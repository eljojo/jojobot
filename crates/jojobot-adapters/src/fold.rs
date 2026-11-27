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

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;

use jojobot_domain::memory::{
    ClaimWrite, Entity, EntityId, Fact, FactAddress, Landed, Memory, MemoryError,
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
                    state.load_leases(
                        renewals
                            .iter()
                            .map(|r| (r.key.as_str(), r.moment.as_str(), r.kept_at, r.changed_at)),
                    )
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
                        state.note_lease(role.as_str(), &kept.moment, kept.kept_at, kept.changed_at)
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

#[cfg(test)]
mod from_state_tests;
#[cfg(test)]
mod landed_tests;
#[cfg(test)]
mod reads_differential_tests;
#[cfg(test)]
mod state_lists_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod supplied_over_the_fold_tests;

#[cfg(test)]
mod kind_tests;

#[cfg(test)]
mod uncertain_serving_tests;
