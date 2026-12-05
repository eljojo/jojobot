//! **What follows the log, with no memory port under it.** A write of the log path commits
//! to the claims State and tells the layers that follow it once, after the append
//! ([`AfterAppend`]). The follower is the one that publishes what the write touched, so the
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
use jojobot_domain::log::claims::{AfterAppend, ClaimsLender, Landed, LeaseGate, Reads};
use jojobot_domain::memory::MemoryError;

use crate::writer::Writer;
use crate::writer::publish::Change;

/// The lender of the writer's State, found at each lend because the ledgers open on the
/// writer's first job: a [`Reads`] made before they open answers once they do.
pub(crate) struct WriterState(pub(crate) Writer);

impl ClaimsLender for WriterState {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        self.0
            .claims_lender()
            .is_some_and(|lender| lender.lend(read))
    }
}

/// **The handle the process writes memory through, as the served process holds it**: the
/// verbs decide over the claims State and commit through `writer`'s own ledgers in its
/// queue. The run lookup reads `writer`'s sessions State. The heartbeat home is `home`'s,
/// given to the handle because the domain reaches no store, and the follower of `writer`
/// publishes what a write changed. The boot and the cases that stand for it both
/// call this, so a case never runs over less than the served path holds.
pub fn served_writes(
    writer: &Writer,
    clock: jojobot_domain::clock::Clock,
    home: &crate::dolt::lease_note::HeartbeatHome,
) -> jojobot_domain::log::claims::Writes {
    jojobot_domain::log::claims::Writes::over_log(writer.write_port(), clock)
        .serialised_by(writer.serial())
        .with_run_bots(served_run_bots(writer))
        .with_must_reporter(Arc::new(crate::report_must))
        .with_lease_home(Arc::new(home.clone()))
        .with_after_append(Arc::new(Follower::over(writer.clone())))
}

/// **Which bot each run belongs to, read from `writer`'s sessions State**: the lookup
/// the served handle holds.
pub fn served_run_bots(writer: &Writer) -> Arc<jojobot_domain::log::claims::job::RunBotsMeasure> {
    jojobot_domain::log::claims::job::run_bots_over(Some(
        jojobot_domain::log::command::Log::new(writer.family_port(), "sessions")
            .serialised_by(writer.serial()),
    ))
}

/// **The follower of one writer's log.** Cheap to clone; clones share one generation.
#[derive(Clone)]
pub struct Follower {
    writer: Writer,
    lender: Arc<dyn ClaimsLender>,
    generation: Arc<AtomicU64>,
    ready: Ready,
    leases: Option<LeaseGate>,
}

/// What a read asks before it answers: `Ok` to read, an error to refuse.
type Ready = Arc<dyn Fn() -> Result<(), MemoryError> + Send + Sync>;

impl Follower {
    /// The follower of `writer`'s own State, whichever ledgers it opens.
    pub fn over(writer: Writer) -> Follower {
        Follower {
            lender: Arc::new(WriterState(writer.clone())),
            writer,
            generation: Arc::new(AtomicU64::new(0)),
            ready: Arc::new(|| Ok(())),
            leases: None,
        }
    }

    /// The follower of `writer`'s publication over a State `lender` lends, for a case that
    /// holds its own seam.
    pub fn over_lender(writer: Writer, lender: Arc<dyn ClaimsLender>) -> Follower {
        Follower {
            writer,
            lender,
            generation: Arc::new(AtomicU64::new(0)),
            ready: Arc::new(|| Ok(())),
            leases: None,
        }
    }

    /// The writer this follower publishes through.
    pub fn writer(&self) -> Writer {
        self.writer.clone()
    }

    /// **Hold every read while `ready` refuses**, as the fold holds them while the rail is
    /// uncertain and its State unfilled.
    pub fn gated(mut self, ready: Ready) -> Follower {
        self.ready = ready;
        self
    }

    /// **Hold a read of a role while the State lacks the renewals the heartbeat home
    /// holds**: the gate retries the load and answers once it succeeds.
    pub fn with_leases(mut self, leases: LeaseGate) -> Follower {
        self.leases = Some(leases);
        self
    }

    /// **The reads of the State.** Every read answers from the State the lender lends,
    /// behind the gate and the lease gate this follower holds.
    pub fn reads(&self) -> Reads {
        let ready = self.ready.clone();
        let reads = Reads::new(self.lender.clone(), Arc::new(move || ready()));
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
impl AfterAppend for Follower {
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
                self.lender.lend(&mut |state| held = state.holders_of(id));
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
