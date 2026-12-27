//! **What the verb layer hands a capture's job.** The domain builds every job
//! ([`CaptureJob::new`]) and owns the door, which is pure. Two parts only the
//! answer's layer can compute are supplied from here: the size of a claim as a
//! read serves it, and the weight of a bot's boot. This file shrinks to those two
//! for the verb, the app path and the engine.
//!
use std::sync::Arc;

use crate::orientation::floor::BootMeasure;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::RunId;
use jojobot_domain::log::claims::job::{CaptureJob, SizeMeasure};
use jojobot_domain::log::claims::turn::Turn;
use jojobot_domain::log::claims::{self, Refuses};

use super::reads_left::ReadsLeft;
use super::*;

/// The size of a claim as a read serves it, on the thing as the State holds it:
/// a capture's and an edit's alike.
fn size_measure(clock: &Clock) -> Arc<SizeMeasure> {
    let clock = *clock;
    Arc::new(move |state, thing, claim| Jojobot::measure_claim(state, thing, claim, clock.now()))
}

/// **The job of jojobot's own captures**: the ledger of release notes it keeps for
/// a bot, and any other record the engine writes for itself. Built once where the
/// stack is assembled and scoped around the engine's writes. The actor is jojobot
/// itself (rule 731); the engine stars no rule and sets no seat count, so it
/// weighs no boot. It reads no run's bot, so a record written inside a bot's run
/// stays jojobot's own.
pub fn engine_capture_job(clock: &Clock) -> CaptureJob {
    CaptureJob {
        actor: Actor::System("jojobot".into()),
        size: size_measure(clock),
        boot: None,
    }
}

impl Jojobot {
    /// **One decision, in the writer**, by the one `job` names. A call that carries a request id
    /// spends it on this save.
    pub(crate) async fn decided<T: Send + 'static, E: Refuses>(
        &self,
        job: CaptureJob,
        run: Option<RunId>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), E> + Send + 'static,
    ) -> Result<T, E> {
        let decided = self.decided_without_id(job, run, decide);
        Box::pin(jojobot_domain::request::armed(decided)).await
    }

    /// [`Self::decided`] for a save whose answer is not kept under a request id.
    pub(crate) async fn decided_without_id<T: Send + 'static, E: Refuses>(
        &self,
        job: CaptureJob,
        run: Option<RunId>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), E> + Send + 'static,
    ) -> Result<T, E> {
        let writes = self
            .writes
            .decide(job.actor.clone(), run.map(|run| run.0), decide);
        Box::pin(claims::job::within(job, Box::pin(writes))).await
    }

    /// The job of the captures one call makes, written by `actor`.
    pub(crate) fn capture_job(&self, actor: &Actor, reads: Arc<ReadsLeft>) -> CaptureJob {
        let mail_available = self.mailboxes.available();
        let (clock, skills) = (*self.clock(), self.skills);
        let mut job = CaptureJob {
            actor: actor.clone(),
            size: size_measure(self.clock()),
            boot: None,
        };
        job.boot = Some(Arc::new(move |view, bot| {
            let floor = BootMeasure {
                view,
                mail_available,
                clock,
                skills,
            }
            .floor(bot);
            if floor.is_none() {
                Jojobot::floor_unmeasured(bot, &reads);
            }
            floor
        }));
        job
    }
}
