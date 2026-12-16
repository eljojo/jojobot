//! **What a served process holds over the claims State**: the reads of it, the load of the
//! renewals the heartbeat home holds, the gate that holds a read of a role until that load
//! succeeds, the fill, and the layer that follows a landed write. It holds a [`Writer`], a
//! lender of the State and a source of renewals, and no store and no image of one.
//!
//! **A write of the log path commits to the State and tells this type once, after the append**
//! ([`Watch::landed`]). It publishes what the write touched, so the search index reads those
//! things again.
//!
//! A State without the renewals serves every role at the moment of its claim, so a read of a
//! role is held until the load succeeds (rule 130).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use jojobot_domain::log::claims::{LeaseGate, Reads, Writes};
use jojobot_domain::log::projection::FamilyLender;
use jojobot_domain::log::watch::{Landed, Watch, Watched};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::session::LeaseRenewal;

use crate::writer::Writer;
use crate::writer::publish::Change;

/// **Where the renewals of the heartbeat home are read from.**
#[async_trait]
pub trait LeaseSource: Send + Sync {
    /// Every renewal the home holds.
    async fn renewals(&self) -> Result<Vec<LeaseRenewal>, MemoryError>;
}

/// **The renewals a state lays over the State, and how a read of a role retries the load**:
/// one reload at a time, and none within the backoff after one failed. A load that succeeds
/// clears the failure, so a staleness that comes later is tried at once.
struct Leases {
    source: Arc<dyn LeaseSource>,
    /// Set when a renewal the home holds could not be read into the State.
    stale: AtomicBool,
    one_at_a_time: tokio::sync::Mutex<()>,
    failed_at: std::sync::Mutex<Option<std::time::Instant>>,
    backoff_ms: AtomicU64,
}

/// **The state a served process keeps over the claims State.** Cheap to clone; clones
/// share it.
#[derive(Clone)]
pub struct ServedState {
    writer: Writer,
    lender: Arc<dyn FamilyLender>,
    generation: Arc<AtomicU64>,
    /// The heartbeat home's renewals. With none, no read of a role is held.
    leases: Option<Arc<Leases>>,
}

impl ServedState {
    /// The state of `writer`'s own State, whichever ledgers it opens.
    pub fn over(writer: Writer) -> ServedState {
        ServedState::over_lender(writer.clone(), Arc::new(writer))
    }

    /// The state over a State `lender` lends, for a case that holds its own seam.
    pub fn over_lender(writer: Writer, lender: Arc<dyn FamilyLender>) -> ServedState {
        ServedState {
            writer,
            lender,
            generation: Arc::new(AtomicU64::new(0)),
            leases: None,
        }
    }

    /// **Hold a read of a role while the State lacks the renewals `source` holds**: the read
    /// retries the load and answers once it succeeds.
    pub fn with_leases(mut self, source: Arc<dyn LeaseSource>) -> ServedState {
        self.leases = Some(Arc::new(Leases {
            source,
            stale: AtomicBool::new(false),
            one_at_a_time: tokio::sync::Mutex::new(()),
            failed_at: std::sync::Mutex::new(None),
            backoff_ms: AtomicU64::new(200),
        }));
        self
    }

    /// **The handle the process writes memory through**: the verbs decide over the claims
    /// State and commit through the writer's own ledgers in its queue. The heartbeat home is
    /// given to the handle because the domain reaches no store, and this state publishes what
    /// a write changed. The boot and the cases that stand for it both call this, so a case
    /// never runs over less than the served path holds.
    pub fn writes(
        &self,
        clock: jojobot_domain::clock::Clock,
        home: &crate::dolt::lease_note::HeartbeatHome,
    ) -> Writes {
        Writes::over_log(self.writer.family_port(), clock)
            .serialised_by(self.writer.serial())
            .with_lease_home(Arc::new(home.clone()))
            .watched_by(Watched::by(Arc::new(self.clone())))
    }

    /// **How many writes of the log path have landed through this state.**
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// The writer this state follows.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// How long after a failed load a read of a role waits before it tries the load again.
    #[cfg(test)]
    pub(crate) fn backing_off_for(&self, millis: u64) {
        let leases = self.leases.as_ref().expect("this state holds renewals");
        leases.backoff_ms.store(millis, Ordering::SeqCst);
    }

    /// Forget when the last load failed, so the next read of a role reloads at once.
    #[cfg(test)]
    pub(crate) fn forget_the_failure(&self) {
        let leases = self.leases.as_ref().expect("this state holds renewals");
        *leases.failed_at.lock().expect("never poisoned") = None;
    }

    /// **The reads of the State**, behind the lease gate when this state holds renewals.
    pub fn reads(&self) -> Reads {
        let reads = Reads::new(self.lender.clone(), Arc::new(|| Ok(())));
        let Some(leases) = self.leases.clone() else {
            return reads;
        };
        let state = self.clone();
        reads.with_leases(LeaseGate::new(
            Arc::new(move || leases.stale.load(Ordering::SeqCst)),
            Arc::new(move || {
                let state = state.clone();
                Box::pin(async move { state.reload().await })
            }),
        ))
    }

    /// **Fill from the State**: lay the renewals over it when a read of them failed and they
    /// are still owed, and tell the subscribers that every name may have moved. It reads
    /// nothing from the store otherwise.
    pub async fn rebuild(&self) -> Result<(), MemoryError> {
        let this = self.clone();
        self.writer
            .run(async move {
                if let Some(leases) = &this.leases
                    && leases.stale.load(Ordering::SeqCst)
                {
                    this.load_in_the_job().await?;
                }
                this.writer.publish(Change::Things {
                    touched: Vec::new(),
                    names_changed: true,
                    generation: None,
                });
                Ok(())
            })
            .await
    }

    /// **Lay the renewals the home holds over the State**, in the writer's queue.
    pub async fn load_leases(&self) -> Result<(), MemoryError> {
        let this = self.clone();
        self.writer
            .run(async move { this.load_in_the_job().await })
            .await
    }

    async fn load_in_the_job(&self) -> Result<(), MemoryError> {
        let Some(leases) = &self.leases else {
            return Ok(());
        };
        match crate::writer::sql::reading(Box::pin(leases.source.renewals())).await {
            Ok(renewals) => {
                self.lender.lend_claims(&mut |state| {
                    state.load_leases(
                        renewals
                            .iter()
                            .map(|r| (r.key.as_str(), r.moment.as_str(), r.kept_at, r.changed_at)),
                    )
                });
                leases.stale.store(false, Ordering::SeqCst);
                *leases.failed_at.lock().expect("never poisoned") = None;
                Ok(())
            }
            Err(unread) => {
                leases.stale.store(true, Ordering::SeqCst);
                // The failure is recorded where the load runs, under the writer, so a fill
                // that succeeds cannot be overwritten by a reader that saw it fail.
                *leases.failed_at.lock().expect("never poisoned") = Some(std::time::Instant::now());
                Err(unread)
            }
        }
    }

    /// **What a read of a role does while the renewals are missing**: it retries the load,
    /// one at a time and not within the backoff after a failure, and answers once the load
    /// succeeds.
    async fn reload(&self) -> Result<(), MemoryError> {
        // A read inside a writer job joins that job and shares nothing: waiting here on a
        // reload queued behind the job would never end.
        if self.writer.inside() {
            return self.load_in_the_job().await;
        }
        let Some(leases) = &self.leases else {
            return Ok(());
        };
        let _one = leases.one_at_a_time.lock().await;
        if !leases.stale.load(Ordering::SeqCst) {
            return Ok(());
        }
        let backoff = std::time::Duration::from_millis(leases.backoff_ms.load(Ordering::SeqCst));
        let failed_at = *leases.failed_at.lock().expect("never poisoned");
        if failed_at.is_some_and(|at| at.elapsed() < backoff) {
            return Err(MemoryError::Store(
                "the heartbeat home could not be read into the State".into(),
            ));
        }
        self.load_leases().await
    }
}

#[async_trait]
impl Watch for ServedState {
    /// **A landed write is counted and published.** The things it touched go to every
    /// subscriber of the writer once the write's job has finished; a write that moved a
    /// handle also names the things that hold either name, so a document that mentions one
    /// is read again.
    async fn landed(&self, landed: &Landed) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let mut touched = landed.touched.clone();
        if landed.names_changed {
            for id in &landed.touched {
                let mut held = Vec::new();
                self.lender
                    .lend_claims(&mut |state| held = state.holders_of(id));
                for holder in held {
                    if !touched.contains(&holder) {
                        touched.push(holder);
                    }
                }
            }
        }
        self.writer.publish(Change::Things {
            touched,
            names_changed: landed.names_changed,
            generation: Some(generation),
        });
    }
}
