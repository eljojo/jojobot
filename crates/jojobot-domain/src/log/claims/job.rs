//! **What a capture hands the writer's job.** Functions called inside the writer's
//! job against the State it holds: one fills the door (the writer's grants, runs
//! and ageing, and the owned keys of the subject's kind), one renders the sizes of
//! the request, one weighs a bot's boot. The
//! port's `capture` still takes only the claim; these travel beside it on the
//! call's context, as the request does, so the claim's path through every wrapper
//! of the port is unchanged.
//!
//! **One constructor builds every job** ([`CaptureJob::new`]), and it builds the
//! door: the door is pure (the actor, the run, the ageing), so it exists once.
//! The two parts only the answer's layer can compute, the size of a claim as a
//! read serves it and the weight of a boot, are passed in.
//!
//! The old store capture route is gone. A capture with no job is decided under
//! the job [`jobless_job`](super::capture_write::jobless_job) builds.

use std::future::Future;
use std::sync::Arc;

use super::{ClaimSize, State};
use crate::actor::Actor;
use crate::log::RunId;
use crate::log::projection::FamilyView;
use crate::memory::{EntityId, Fact, MemoryError};

/// A boot rendered from the writer's held families, with no reads outside them.
pub type BootMeasure = dyn Fn(FamilyView<'_>, &EntityId) -> Option<super::BootSize> + Send + Sync;

/// **The size of a claim on a thing as a read would serve it, and the room one answer has for
/// it**: with no claim, of the thing's own row. `None` for a thing the State does not hold. Pure. It is the answer's
/// arithmetic, so the layer that renders answers supplies it. A capture and an edit
/// ask the same measure, so the two are held to one limit.
pub type SizeMeasure = dyn Fn(&State, &EntityId, Option<&Fact>) -> Option<ClaimSize> + Send + Sync;

/// **What a call hands the writer**: who writes, and the two sizes only the layer that renders
/// answers can measure.
#[derive(Clone)]
pub struct CaptureJob {
    /// Who the call is written by: the entity paths take it from here.
    pub actor: Actor,
    pub size: Arc<SizeMeasure>,
    pub boot: Option<Arc<BootMeasure>>,
}

/// **Which bot each run belongs to, read from the sessions State** at the position
/// the claims are read at. A run no card answers to names nobody. A read that fails
/// refuses the write: a run whose bot was never read is not a run with no bot
/// (rule 130).
pub fn run_bots(
    view: &FamilyView<'_>,
    runs: impl IntoIterator<Item = RunId>,
) -> Result<std::collections::BTreeMap<RunId, EntityId>, MemoryError> {
    let mut bots = std::collections::BTreeMap::new();
    for run in runs {
        let found = crate::log::sessions::run_named(view.sessions, &run.0).map_err(|error| {
            MemoryError::Store(format!(
                "the bot of the run {} could not be read: {error}",
                run.0
            ))
        })?;
        if let Some(bot) = found.and_then(|found| view.claims.handle(&found.bot)) {
            bots.insert(run, bot);
        }
    }
    Ok(bots)
}

tokio::task_local! {
    static JOB: CaptureJob;
}

/// Run `work` with `job` visible to the capture it makes.
pub async fn within<F: Future>(job: CaptureJob, work: F) -> F::Output {
    JOB.scope(job, work).await
}

/// **A fresh identity for the claim a capture creates.** Drawn from the system's
/// entropy: the State holds no counter for it, and an imported record's identity
/// is made from the thing and its label, so the two cannot meet.
pub fn fresh_record() -> crate::log::RecordId {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system draws entropy");
    crate::log::RecordId(format!(
        "new-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

/// The job of the call in flight, when it carries one.
pub fn current() -> Option<CaptureJob> {
    JOB.try_with(Clone::clone).ok()
}

/// **Who the call in flight is written by.** A call with no job is the engine's own,
/// which no app is.
pub fn current_actor() -> Actor {
    current().map_or_else(|| Actor::System("jojobot".to_string()), |job| job.actor)
}

/// Run `work` under a job taken from [`current`] on another task.
pub(crate) async fn carried<F: Future>(job: Option<CaptureJob>, work: F) -> F::Output {
    match job {
        Some(job) => JOB.scope(job, work).await,
        None => work.await,
    }
}

#[cfg(any(test, feature = "testing"))]
mod testing;
#[cfg(any(test, feature = "testing"))]
pub use testing::test_job;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::context::Context;

    fn job() -> CaptureJob {
        CaptureJob {
            boot: None,
            actor: Actor::System("a case".into()),
            size: Arc::new(|_, _, _| None),
        }
    }

    /// **The job travels with a write onto its owned task**, as the request
    /// does: a write handed to the writer's task still finds it.
    #[tokio::test]
    async fn the_job_reaches_the_task_that_owns_the_write() {
        assert!(
            current().is_none(),
            "no job outside a call that carries one"
        );
        let context = within(job(), async { Context::capture() }).await;
        let found = tokio::spawn(context.run(async { current().is_some() }))
            .await
            .expect("the owned task ends");
        assert!(found, "the owned task sees the job of the call");

        let bare = Context::capture();
        let found = tokio::spawn(bare.run(async { current().is_some() }))
            .await
            .expect("the owned task ends");
        assert!(!found, "a call with no job leaves none on the owned task");
    }
}
