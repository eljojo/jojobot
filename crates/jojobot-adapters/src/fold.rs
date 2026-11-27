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

use jojobot_domain::memory::{EntityId, Memory, MemoryError};
#[cfg(test)]
use jojobot_domain::memory::{
    Fact, FactAddress, search,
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

    /// Answer when the fold is filled; `None` sends the read to the store.
    fn held(&self) -> Option<()> {
        self.filled.load(Ordering::SeqCst).then_some(())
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
