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
use jojobot_domain::log::claims::Measures;
use jojobot_domain::log::claims::job::{CaptureJob, SizeMeasure, SizeOf};

use super::reads_left::ReadsLeft;
use super::*;

/// The size of a claim as a read serves it, on the thing as the State holds it:
/// a capture's and an edit's alike.
fn size_measure(clock: &Clock) -> Arc<SizeMeasure> {
    let clock = *clock;
    Arc::new(move |state, claim| Jojobot::measure_claim(state, claim, clock.now()))
}

/// **The job of jojobot's own captures**: the ledger of release notes it keeps for
/// a bot, and any other record the engine writes for itself. Built once where the
/// stack is assembled and scoped around the engine's writes. The actor is jojobot
/// itself (rule 731); the engine stars no rule and sets no seat count, so it
/// weighs no boot. It reads no run's bot, so a record written inside a bot's run
/// stays jojobot's own.
pub fn engine_capture_job(clock: &Clock) -> CaptureJob {
    CaptureJob::new(&Actor::System("jojobot".into()), size_measure(clock), None)
        .reading_no_run_bot()
}

impl Jojobot {
    /// The job of the captures one call makes, written by `actor`.
    pub(crate) fn capture_job(&self, actor: &Actor, reads: Arc<ReadsLeft>) -> CaptureJob {
        let mail_available = self.mailboxes.available();
        let (clock, skills) = (*self.clock(), self.skills);
        CaptureJob::new(
            actor,
            size_measure(self.clock()),
            Some(Arc::new(move |view, new, request| Measures {
                claim: Jojobot::measure_claim(view.claims, SizeOf::New(new), clock.now()),
                boot_floor: if request.could_grow_the_boot_floor() {
                    BootMeasure {
                        view,
                        mail_available,
                        clock,
                        skills,
                    }
                    .capture(new, &reads)
                } else {
                    None
                },
            })),
        )
    }
}
