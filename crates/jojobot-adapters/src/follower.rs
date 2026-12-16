//! **What follows the log, with no memory port under it.** A write of the log path commits
//! to the claims State and tells the layers that follow it once, after the append
//! ([`Watch::landed`]). The follower is the one that publishes what the write touched, so the
//! search index reads those things again, and counts the change in the generation a read of
//! the write summary serves. It holds a [`Writer`] and a lender of the State and nothing
//! else: no store and no image of one.
//!
//! The fold did this with an image of the store beneath it. A process that serves over the
//! log needs the State alone, so the follower keeps what a write must tell and leaves the
//! image to the fold, which goes with the memory port.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use jojobot_domain::log::claims::{LeaseGate, Reads};
use jojobot_domain::log::projection::FamilyLender;
use jojobot_domain::log::watch::{Landed, Watch, Watched};

use crate::ledger_seam::WriterPort;
use crate::writer::Writer;
use crate::writer::publish::Change;

/// **The handle the process writes memory through, as the served process holds it**: the
/// verbs decide over the claims State and commit through `writer`'s own ledgers in its
/// queue. The heartbeat home is `home`'s,
/// given to the handle because the domain reaches no store, and the follower of `writer`
/// publishes what a write changed. The boot and the cases that stand for it both
/// call this, so a case never runs over less than the served path holds.
pub fn served_writes(
    writer: &Writer,
    clock: jojobot_domain::clock::Clock,
    home: &crate::dolt::lease_note::HeartbeatHome,
) -> jojobot_domain::log::claims::Writes {
    jojobot_domain::log::claims::Writes::over_log(writer.family_port(), clock)
        .serialised_by(writer.serial())
        .with_lease_home(Arc::new(home.clone()))
        .watched_by(Watched::by(Arc::new(Follower::over(writer.clone()))))
}

/// **The follower of one writer's log.** Cheap to clone; clones share one generation.
#[derive(Clone)]
pub struct Follower {
    writer: Writer,
    lender: Arc<dyn FamilyLender>,
    generation: Arc<AtomicU64>,
    leases: Option<LeaseGate>,
}

impl Follower {
    /// The follower of `writer`'s own State, whichever ledgers it opens.
    pub fn over(writer: Writer) -> Follower {
        Follower {
            lender: Arc::new(WriterPort(writer.clone())),
            writer,
            generation: Arc::new(AtomicU64::new(0)),
            leases: None,
        }
    }

    /// The follower of `writer`'s publication over a State `lender` lends, for a case that
    /// holds its own seam.
    pub fn over_lender(writer: Writer, lender: Arc<dyn FamilyLender>) -> Follower {
        Follower {
            writer,
            lender,
            generation: Arc::new(AtomicU64::new(0)),
            leases: None,
        }
    }

    /// The writer this follower publishes through.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// **Hold a read of a role while the State lacks the renewals the heartbeat home
    /// holds**: the gate retries the load and answers once it succeeds.
    pub fn with_leases(mut self, leases: LeaseGate) -> Follower {
        self.leases = Some(leases);
        self
    }

    /// **The reads of the State.** Every read answers from the State the lender lends,
    /// behind the lease gate this follower holds.
    pub fn reads(&self) -> Reads {
        let reads = Reads::new(self.lender.clone(), Arc::new(|| Ok(())));
        match &self.leases {
            Some(leases) => reads.with_leases(leases.clone()),
            None => reads,
        }
    }

    /// **How many writes of the log path have landed through this follower.** A read of the
    /// write summary serves it, so a client can tell that something changed.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Watch for Follower {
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
