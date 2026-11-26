//! **What a process that serves from the claims State needs besides the State**: the gate
//! that holds every read while the rail is uncertain and the State is unfilled, the load of
//! the renewals the heartbeat home holds, and the fill. It holds a [`Writer`], a lender of
//! the State and a source of renewals, and no store and no image of one.
//!
//! The fold held these with an image beneath them. They are the same rules (rule 130): a
//! State without the renewals serves every role at the moment of its claim, so a read of a
//! role is held until the load succeeds.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use jojobot_domain::log::claims::{ClaimsLender, LeaseGate, Reads};
use jojobot_domain::memory::{Memory, MemoryError};
use jojobot_domain::session::LeaseRenewal;

use crate::dolt::memory::DoltMemory;
use crate::follower::{Follower, WriterState};
use crate::writer::Writer;
use crate::writer::publish::Change;

/// **Where the renewals of the heartbeat home are read from.**
#[async_trait]
pub trait LeaseSource: Send + Sync {
    /// Every renewal the home holds.
    async fn renewals(&self) -> Result<Vec<LeaseRenewal>, MemoryError>;
}

#[async_trait]
impl LeaseSource for DoltMemory {
    async fn renewals(&self) -> Result<Vec<LeaseRenewal>, MemoryError> {
        Memory::lease_renewals(self, None).await
    }
}

/// **How a read of a role retries the lease load**: one reload at a time, and none within
/// the backoff after one failed. A recovery of any kind clears the failure, so a staleness
/// that comes later is tried at once.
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

/// **The state a served process keeps beside the claims State.** Cheap to clone; clones
/// share it.
#[derive(Clone)]
pub struct ServedState {
    writer: Writer,
    lender: Arc<dyn ClaimsLender>,
    source: Arc<dyn LeaseSource>,
    /// Set by a fill; cleared when a load of the renewals fails, so every read is held again
    /// while the rail is uncertain.
    filled: Arc<AtomicBool>,
    /// Set when a renewal the home holds could not be read into the State.
    stale: Arc<AtomicBool>,
    retry: Arc<LeaseRetry>,
}

impl ServedState {
    /// The state of `writer`'s own State, whichever ledgers it opens.
    pub fn new(writer: Writer, source: Arc<dyn LeaseSource>) -> ServedState {
        let lender = Arc::new(WriterState(writer.clone()));
        ServedState::over_lender(writer, lender, source)
    }

    /// The state over a State `lender` lends, for a case that holds its own seam.
    pub fn over_lender(
        writer: Writer,
        lender: Arc<dyn ClaimsLender>,
        source: Arc<dyn LeaseSource>,
    ) -> ServedState {
        ServedState {
            writer,
            lender,
            source,
            filled: Arc::new(AtomicBool::new(false)),
            stale: Arc::new(AtomicBool::new(false)),
            retry: Arc::new(LeaseRetry::default()),
        }
    }

    /// The writer this state follows.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// How long after a failed load a read of a role waits before it tries the load again.
    #[cfg(test)]
    pub(crate) fn backing_off_for(&self, millis: u64) {
        self.retry.backoff_ms.store(millis, Ordering::SeqCst);
    }

    /// Forget when the last load failed, so the next read of a role reloads at once.
    #[cfg(test)]
    pub(crate) fn forget_the_failure(&self) {
        *self.retry.failed_at.lock().expect("never poisoned") = None;
    }

    /// **The reads of the State**, behind the gate and the lease gate this state holds.
    pub fn reads(&self) -> Reads {
        let this = self.clone();
        let stale = self.clone();
        let reloaded = self.clone();
        Follower::over_lender(self.writer.clone(), self.lender.clone())
            .gated(Arc::new(move || this.readable()))
            .with_leases(LeaseGate::new(
                Arc::new(move || stale.stale.load(Ordering::SeqCst)),
                Arc::new(move || {
                    let state = reloaded.clone();
                    Box::pin(async move { state.reload().await })
                }),
            ))
            .reads()
    }

    fn readable(&self) -> Result<(), MemoryError> {
        if self.writer.rail_uncertain("memory") && !self.filled.load(Ordering::SeqCst) {
            return Err(MemoryError::Store(
                "the uncertain rail has no published image".into(),
            ));
        }
        Ok(())
    }

    /// **Fill from the State**: lay the renewals over it when a read of them failed and they
    /// are still owed, mark it filled and tell the subscribers that every name may have
    /// moved. It reads nothing from the store otherwise.
    pub async fn rebuild(&self) -> Result<(), MemoryError> {
        let this = self.clone();
        self.writer
            .run(async move {
                if this.stale.load(Ordering::SeqCst) {
                    this.load_in_the_job().await?;
                }
                this.filled.store(true, Ordering::SeqCst);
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
        match crate::writer::sql::reading(Box::pin(self.source.renewals())).await {
            Ok(renewals) => {
                self.lender.lend(&mut |state| {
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
                self.stale.store(false, Ordering::SeqCst);
                *self.retry.failed_at.lock().expect("never poisoned") = None;
                Ok(())
            }
            Err(unread) => {
                self.stale.store(true, Ordering::SeqCst);
                // The failure is recorded where the load runs, under the writer, so a fill
                // that succeeds cannot be overwritten by a reader that saw it fail.
                *self.retry.failed_at.lock().expect("never poisoned") =
                    Some(std::time::Instant::now());
                self.filled.store(false, Ordering::SeqCst);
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
        let retry = self.retry.clone();
        let _one = retry.one_at_a_time.lock().await;
        if !self.stale.load(Ordering::SeqCst) {
            return Ok(());
        }
        let backoff = std::time::Duration::from_millis(retry.backoff_ms.load(Ordering::SeqCst));
        let failed_at = *retry.failed_at.lock().expect("never poisoned");
        if failed_at.is_some_and(|at| at.elapsed() < backoff) {
            return Err(MemoryError::Store(
                "the heartbeat home could not be read into the State".into(),
            ));
        }
        self.load_leases().await
    }
}
