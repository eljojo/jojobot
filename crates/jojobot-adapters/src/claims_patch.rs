//! **The edit job's admission**, run inside a writer job over the claims State the
//! writer's seam holds, as [`crate::claims_capture`] runs a capture. The held State
//! is caught up to the log, the door is filled, and [`prepare_patch_judged`] decides. What
//! it admits is added to the open transaction's batch and applied to the State when
//! the commit is acknowledged. Nothing is read from the store before or after.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::Timestamp;
use jiff::civil::Date;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::job::{self, CaptureJob};
use jojobot_domain::log::claims::{
    ClaimEvent, Declined, Door, PatchRequest, Refusal, Route, prepare_account_after_edit,
    prepare_after_edit, prepare_patch_judged, retraction_account,
};
use jojobot_domain::log::{RecordId, RunId};
use jojobot_domain::memory::{EntityId, FactAddress, FactPatch, MemoryError, NewFact, RETRACTS};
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
        actor: job::current().map_or_else(|| Actor::Bot(caller.clone()), |job| job.actor),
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
        retraction: false,
    }
}

/// **What the rules of the declared types found besides a refusal.** A rule that
/// cannot be read does not refuse a write, and the type is named in the log so the
/// damage is seen. A claim a written reason lifted is named too, so the override
/// outlives the answer (rule 545).
pub(crate) fn report_must(verdict: jojobot_domain::memory::must::MustVerdict) {
    for name in verdict.unreadable {
        tracing::warn!(
            r#type = %name,
            "the `must` stored for this type does not read, so it was not applied"
        );
    }
    for name in verdict.overridden {
        tracing::warn!(
            r#type = %name,
            "a claim that did not meet the `must` of this type was written under a written reason"
        );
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
        let (admitted, verdict) = prepare_patch_judged(state, declared, &request)?;
        report_must(verdict);
        let (record, day) = revised(&admitted).map_or_else(
            || (None, at.to_zoned(jiff::tz::TimeZone::UTC).date()),
            |(record, day)| (Some(record.clone()), day),
        );
        edited = record;
        Ok((admitted, day))
    })?;
    Ok(staged.map(|staged| (staged, edited.expect("an admitted edit revises its claim"))))
}

/// **What an act admitted**: the records it wrote, beside the staged events.
pub(crate) struct Landed {
    pub staged: Staged,
    /// The record the edit revised: the claim edited, or the claim taken back.
    pub edited: RecordId,
    /// The account a retraction wrote.
    pub account: Option<RecordId>,
    /// The companion claim.
    pub claimed: Option<RecordId>,
}

/// **Decide the edit of the claim at `address` and what is written beside it as one
/// act**: the account of a retraction when `retraction` names a reason and a day,
/// and a claim about the same thing when `claim` is given. The edit is decided
/// first, then each of the others over the State the one before leaves, so a
/// refusal of any adds nothing.
pub(crate) async fn admit_act(
    seam: &Arc<Seam>,
    mut request: PatchRequest,
    retraction: Option<(Option<&str>, Date)>,
    claim: Option<&NewFact>,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Result<Landed, Declined>, MemoryError> {
    request.retraction = retraction.is_some();
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    // Each claim written beside the edit, what it is called in a refusal, and for the
    // account of a retraction the address of the claim it takes back.
    let mut beside = Vec::new();
    if let Some((reason, day)) = retraction {
        let address = request.address.clone();
        let mut account = match seam.read_claims(|state| {
            retraction_account(state, &address, reason, day)
                .map_err(|refusal| refusal.declined(state))
        }) {
            Ok(account) => account,
            Err(declined) => return Ok(Err(declined)),
        };
        // A capture refuses the key that names the claim taken back: it is written
        // beside the claim, after the capture is decided.
        let taken_back = account.fields.remove(RETRACTS);
        let mut account = request_of_fact(seam, &account, job, at).await?;
        // The account is the engine's own record, under the writer of the call.
        account.route = Route::Engine;
        account.door.actor = actor.clone();
        account.door.run = run.clone();
        beside.push((account, "taken back", taken_back));
    }
    if let Some(claim) = claim {
        let capture = request_of_fact(seam, claim, job, at).await?;
        let edited = if retraction.is_some() {
            "taken back"
        } else {
            "edited"
        };
        beside.push((capture, edited, None));
    }
    let mut edited = None;
    let staged = stage(seam, &actor, run.clone(), at, |state, declared| {
        let (mut admitted, verdict) = prepare_patch_judged(state, declared, &request)?;
        report_must(verdict);
        let record = revised(&admitted)
            .expect("an admitted edit revises its claim")
            .0
            .clone();
        let home = state
            .record(&record)
            .map(|held| state.survivor(&held.claim.home).clone());
        let mut day = None;
        for (request, what, taken_back) in &beside {
            // The claim written beside is about the same thing as the one edited.
            let same_thing = state
                .resolve(&request.subject)
                .is_some_and(|subject| Some(state.survivor(subject)) == home.as_ref());
            if !same_thing {
                let named = home
                    .as_ref()
                    .and_then(|object| state.handle(object))
                    .map_or_else(String::new, |handle| handle.to_string());
                return Err(Box::new(Refusal::Invalid(MemoryError::InvalidFact(
                    format!(
                        "the claim is about {}, and the claim {what} is about {named}",
                        request.subject
                    ),
                ))));
            }
            // **Each is judged over the State the ones before leave**, as separate
            // calls would be.
            let next = match taken_back {
                Some(taken_back) => {
                    prepare_account_after_edit(state, declared, &admitted, at, request, taken_back)?
                }
                None => prepare_after_edit(
                    state,
                    declared,
                    &admitted,
                    &actor,
                    run.clone(),
                    at,
                    request,
                )?,
            };
            admitted.extend(next);
            day = Some(request.draft.recorded_at);
        }
        edited = Some(record);
        Ok((
            admitted,
            day.unwrap_or_else(|| at.to_zoned(jiff::tz::TimeZone::UTC).date()),
        ))
    })?;
    let mut written = beside.iter().map(|(request, _, _)| request.record.clone());
    let (account, claimed) = match (retraction.is_some(), claim.is_some()) {
        (true, true) => (written.next(), written.next()),
        (true, false) => (written.next(), None),
        (false, _) => (None, written.next()),
    };
    Ok(staged.map(|staged| Landed {
        staged,
        edited: edited.expect("an admitted edit revises its claim"),
        account,
        claimed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::log::claims::job::{self, within};
    use jojobot_domain::memory::{FactId, Memory, NewEntity};
    use jojobot_domain::session::role_write::RoleWrite;

    #[tokio::test]
    async fn a_bookkeeping_patch_keeps_the_actor_of_its_prepared_job() {
        let caller = EntityId("bot:marge".into());
        let address = FactAddress::new(EntityId("role:alpha".into()), FactId("f1".into()));
        let make = || {
            request_of(
                &address,
                RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
                &caller,
                BTreeMap::new(),
                None,
                jiff::civil::date(2026, 10, 9),
            )
        };
        assert_eq!(make().door.actor, Actor::Bot(caller.clone()));
        let engine = Actor::System("jojobot".into());
        let request = within(job::test_job(&engine), async { make() }).await;
        assert_eq!(request.door.actor, engine);
        assert_eq!(request.door.run, Some(RunId("alpha".into())));
    }

    #[tokio::test]
    async fn a_bookkeeping_patch_records_the_engine_actor_in_the_log() {
        use crate::dolt::migrate;
        let pool = crate::testing::shared_database("bookkeepingactor")
            .await
            .expect("a database");
        migrate::run(&pool).await.expect("the schema");
        let memory = crate::testing::TestStore::open(&pool).await.into_folded();
        let caller = EntityId("bot:marge".into());
        let role = EntityId("role:alpha".into());
        memory
            .add_entity(NewEntity::new(caller.clone(), "Marge", "fixture"))
            .await
            .expect("created")
            .written()
            .expect("admitted");
        let mut object = NewEntity::new(role.clone(), "Alpha", "fixture");
        object.parent = Some(caller.clone());
        memory
            .add_entity(object)
            .await
            .expect("created")
            .written()
            .expect("admitted");
        let now = Timestamp::now();
        let patch = RoleWrite::Claim {
            claimant: "alpha",
            now,
            agent: None,
            runs_agent: None,
        }
        .patch("alpha");
        let mut first = NewFact::about(
            role.clone(),
            jojobot_domain::session::role_keys::role_claim_content("alpha"),
            now.to_zoned(jiff::tz::TimeZone::UTC).date(),
        );
        first.fields = patch.fields;
        first.derived = patch.derived;
        first.session = patch.session;
        let engine = Actor::System("jojobot".into());
        let fact = within(job::test_job(&engine), memory.capture(first))
            .await
            .expect("captured")
            .written()
            .expect("admitted");
        within(
            job::test_job(&engine),
            memory.update_fact(
                &fact.address(),
                RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
                &caller,
            ),
        )
        .await
        .expect("released")
        .written()
        .expect("admitted");
        let events = memory
            .writer()
            .shared_log(&pool)
            .read_from(jojobot_domain::log::Position(0), 1000)
            .await
            .expect("the log");
        let actors: Vec<_> = events
            .iter()
            .flat_map(|batch| batch.members().to_vec())
            .filter_map(|member| crate::claims_log::codec::decode_own(&member).ok().flatten())
            .filter(|event| matches!(event.payload, ClaimEvent::RecordRevised { .. }))
            .map(|event| event.actor)
            .collect();
        assert_eq!(actors, vec![Some(engine)]);
        assert_eq!(
            memory.fields(&role).await.expect("fields").get("holder"),
            None
        );
    }
}
