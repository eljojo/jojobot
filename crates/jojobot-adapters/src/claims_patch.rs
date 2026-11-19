//! **The edit job's admission**, run inside a writer job over the claims State the
//! writer's seam holds, as [`crate::claims_capture`] runs a capture. The held State
//! is caught up to the log, the door is filled, and [`prepare_patch`] decides. What
//! it admits is added to the open transaction's batch and applied to the State when
//! the commit is acknowledged. Nothing is read from the store before or after.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::job::CaptureJob;
use jojobot_domain::log::claims::{
    ClaimEvent, Declined, Door, PatchRequest, Refusal, prepare_after_edit, prepare_patch,
};
use jojobot_domain::log::{RecordId, RunId};
use jojobot_domain::memory::{EntityId, FactAddress, FactPatch, MemoryError, NewFact};
use jojobot_domain::session::RoleState;

use crate::claims_capture::{Staged, request_of_fact, stage};
use crate::ledger_seam::Seam;

/// **The request of an edit**, with its door. `runs` names the bot each run belongs
/// to, as the sessions say; a run no bot is named for is judged by the bot the first
/// write of its claims names.
pub(crate) fn request_of(
    address: &FactAddress,
    patch: FactPatch,
    caller: &EntityId,
    runs: BTreeMap<RunId, EntityId>,
    lease: Option<RoleState>,
    today: jiff::civil::Date,
) -> PatchRequest {
    let door = Door {
        actor: Actor::Bot(caller.clone()),
        owned_keys: Default::default(),
        owner_revoked: false,
        measures: Default::default(),
        runs,
        run: patch.session.clone().map(RunId),
        aged_before: patch.aged_before,
    };
    PatchRequest {
        address: address.to_string(),
        patch,
        door,
        lease,
        today,
    }
}

/// **The record an edit revises**, and the day a claim the batch must write is dated.
fn revised(admitted: &[ClaimEvent]) -> Option<(&RecordId, jiff::civil::Date)> {
    admitted.iter().find_map(|event| match event {
        ClaimEvent::RecordRevised { record, claim } => Some((record, claim.recorded_at)),
        _ => None,
    })
}

/// **Decide the edit of the claim at `address`** and add what it admits to the open
/// transaction's batch. A refusal adds nothing. Answers what was staged and the
/// record the edit revised.
pub(crate) async fn admit_patch(
    seam: &Arc<Seam>,
    request: PatchRequest,
    at: Timestamp,
) -> Result<Result<(Staged, RecordId), Declined>, MemoryError> {
    seam.settle()
        .await
        .map_err(|why| MemoryError::Store(why.to_string()))?;
    seam.settle_claims()
        .await
        .map_err(|why| MemoryError::Store(why.to_string()))?;
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    let mut edited = None;
    let staged = stage(seam, &actor, run, at, |state, declared| {
        let admitted = prepare_patch(state, declared, &request)?;
        let (record, day) = revised(&admitted).map_or_else(
            || (None, at.to_zoned(jiff::tz::TimeZone::UTC).date()),
            |(record, day)| (Some(record.clone()), day),
        );
        edited = record;
        Ok((admitted, day))
    })?;
    Ok(staged.map(|staged| (staged, edited.expect("an admitted edit revises its claim"))))
}

/// **Decide the edit of the claim at `address` and a claim about the same thing as
/// one act.** The edit is decided first, then the claim over the same State, so a
/// refusal of either adds nothing. Answers what was staged, the record the edit
/// revised and the record of the new claim.
pub(crate) async fn admit_patch_with_claim(
    seam: &Arc<Seam>,
    request: PatchRequest,
    claim: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Result<(Staged, RecordId, RecordId), Declined>, MemoryError> {
    let capture = request_of_fact(seam, claim, job, at).await?;
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    let mut edited = None;
    let staged = stage(seam, &actor, run, at, |state, declared| {
        let mut admitted = prepare_patch(state, declared, &request)?;
        let record = revised(&admitted)
            .expect("an admitted edit revises its claim")
            .0
            .clone();
        let home = state
            .record(&record)
            .map(|held| state.survivor(&held.claim.home).clone());
        let same_thing = state
            .resolve(&capture.subject)
            .is_some_and(|subject| Some(state.survivor(subject)) == home.as_ref());
        if !same_thing {
            let named = |object: Option<&jojobot_domain::log::ObjectId>| {
                object
                    .and_then(|object| state.handle(object))
                    .map_or_else(String::new, |handle| handle.to_string())
            };
            return Err(Box::new(Refusal::Invalid(MemoryError::InvalidFact(
                format!(
                    "the claim is about {}, and the claim edited is about {}",
                    capture.subject,
                    named(home.as_ref())
                ),
            ))));
        }
        edited = Some(record);
        // **The claim is judged over the State the edit leaves**, as two calls would.
        let beside = prepare_after_edit(
            state,
            declared,
            &admitted,
            &request.door.actor,
            request.door.run.clone(),
            at,
            &capture,
        )?;
        admitted.extend(beside);
        Ok((admitted, capture.draft.recorded_at))
    })?;
    Ok(staged.map(|staged| {
        (
            staged,
            edited.expect("an admitted edit revises its claim"),
            capture.record.clone(),
        )
    }))
}
