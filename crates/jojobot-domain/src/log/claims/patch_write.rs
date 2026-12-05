//! **The admission of an edit, decided over the claims State and committed by the
//! caller**, as [`capture_write`](super::capture_write) decides a capture. The door is
//! filled and [`prepare_patch_judged`] decides. What it admits comes back as events;
//! the caller appends them as one batch through the
//! [`WritePort`](super::WritePort). Nothing is read from the store before or after.
//!
//! The rules of the declared types may find something besides a refusal: a rule that
//! cannot be read, and a claim a written reason lifted. The decision answers that
//! verdict beside the events and the caller reports it, because the domain logs
//! nothing.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;

use super::capture_write::{Staged, StateView, request_of_fact, stage};
use super::job::{self, CaptureJob};
use super::{
    ClaimEvent, Declined, Door, PatchRequest, Refusal, Route, prepare_account_after_edit,
    prepare_after_edit, prepare_patch_judged, retraction_account,
};
use crate::actor::Actor;
use crate::log::{RecordId, RunId};
use crate::memory::must::MustVerdict;
use crate::memory::{EntityId, FactAddress, FactPatch, MemoryError, NewFact, RETRACTS};

/// **The request of an edit**, with its door. `runs` names the bot each run belongs
/// to, as the sessions say; a run no bot is named for is judged by the bot the first
/// write of its claims names.
pub fn request_of(
    address: &FactAddress,
    patch: FactPatch,
    caller: &EntityId,
    runs: BTreeMap<RunId, EntityId>,
    today: Date,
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
        today,
        retraction: false,
    }
}

/// **The key the rows file a State object under.** A stored thing is filed under its
/// own id. A record the build supplies has no row, so the rows file it by the handle
/// it answers to; the State names it by its permanent supply identity, which no row
/// reader looks for.
pub fn storage_key_in(state: &super::State, object: &crate::log::ObjectId) -> EntityId {
    match object.0.strip_prefix(super::import::SUPPLY_PREFIX) {
        Some(first_handle) => state
            .handle(object)
            .unwrap_or_else(|| EntityId(first_handle.to_string())),
        None => EntityId(object.0.clone()),
    }
}

/// **The object a row is filed under**, the inverse of [`storage_key_in`]. A key with no
/// supply prefix is the object's own id when the State holds that object. Any other key is
/// read as a spelling: a supplied record's handle, and a row a handle once filed. **A merge
/// is not followed**, so the caller sees the object the key named and can tell a folded
/// object from its survivor.
pub fn object_filed_under(state: &super::State, key: &str) -> Option<crate::log::ObjectId> {
    let own = crate::log::ObjectId(key.to_string());
    if !key.starts_with(super::import::SUPPLY_PREFIX) && state.holds_object(&own) {
        return Some(own);
    }
    state.address_object(key).cloned()
}

/// **What an edit landed**, as the receipt of its call keeps it: the address of the
/// claim and the key its thing is filed under.
pub fn landed_of(state: &super::State, address: &FactAddress, record: &RecordId) -> String {
    let home = state
        .record(record)
        .map(|held| storage_key_in(state, &held.claim.home));
    crate::request::claim_landed(
        &address.to_string(),
        home.as_ref().map_or("", |home| home.as_str()),
        None,
    )
}

/// **The record an edit revises**, and the day a claim the batch must write is dated.
fn revised(admitted: &[ClaimEvent]) -> Option<(&RecordId, Date)> {
    admitted.iter().find_map(|event| match event {
        ClaimEvent::RecordRevised { record, claim } => Some((record, claim.recorded_at)),
        _ => None,
    })
}

/// **What an edit admitted**: the events, the record it revised, and what the rules
/// of the declared types found besides a refusal.
pub struct Patched {
    pub staged: Staged,
    pub edited: RecordId,
    pub verdict: MustVerdict,
}

/// **Decide the edit of the claim at `address`.** A refusal stages nothing.
pub fn admit_patch(
    view: &impl StateView,
    request: PatchRequest,
    at: Timestamp,
) -> Result<Result<Patched, Declined>, MemoryError> {
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    let mut edited = None;
    let mut found = None;
    let size = job::current().map(|job| job.size);
    let staged = stage(view, &actor, run, at, |state, declared| {
        let (admitted, verdict) = prepare_patch_judged(state, declared, &request, size.as_deref())?;
        let (record, day) = revised(&admitted).map_or_else(
            || (None, at.to_zoned(jiff::tz::TimeZone::UTC).date()),
            |(record, day)| (Some(record.clone()), day),
        );
        edited = record;
        found = Some(verdict);
        Ok((admitted, day))
    })?;
    Ok(staged.map(|staged| Patched {
        staged,
        edited: edited.expect("an admitted edit revises its claim"),
        verdict: found.expect("a decided edit has a verdict"),
    }))
}

/// **What an act admitted**: the records it wrote, beside the staged events.
pub struct Landed {
    pub staged: Staged,
    /// The record the edit revised: the claim edited, or the claim taken back.
    pub edited: RecordId,
    /// The account a retraction wrote.
    pub account: Option<RecordId>,
    /// The companion claim.
    pub claimed: Option<RecordId>,
    /// What the rules of the declared types found besides a refusal.
    pub verdict: MustVerdict,
}

/// **Decide the edit of the claim at `address` and what is written beside it as one
/// act**: the account of a retraction when `retraction` names a reason and a day,
/// and a claim about the same thing when `claim` is given. The edit is decided
/// first, then each of the others over the State the one before leaves, so a
/// refusal of any adds nothing.
pub async fn admit_act(
    view: &impl StateView,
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
        let mut account = match view.view(|state| {
            retraction_account(state, &address, reason, day)
                .map_err(|refusal| refusal.declined(state))
        })? {
            Ok(account) => account,
            Err(declined) => return Ok(Err(declined)),
        };
        // A capture refuses the key that names the claim taken back: it is written
        // beside the claim, after the capture is decided.
        let taken_back = account.fields.remove(RETRACTS);
        let mut account = request_of_fact(view, &account, job, at).await?;
        // The account is the engine's own record, under the writer of the call.
        account.route = Route::Engine;
        account.door.actor = actor.clone();
        account.door.run = run.clone();
        beside.push((account, "taken back", taken_back));
    }
    if let Some(claim) = claim {
        let capture = request_of_fact(view, claim, job, at).await?;
        let edited = if retraction.is_some() {
            "taken back"
        } else {
            "edited"
        };
        beside.push((capture, edited, None));
    }
    let mut edited = None;
    let mut found = None;
    let staged = stage(view, &actor, run.clone(), at, |state, declared| {
        let (mut admitted, verdict) =
            prepare_patch_judged(state, declared, &request, Some(job.size.as_ref()))?;
        found = Some(verdict);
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
        verdict: found.expect("a decided edit has a verdict"),
    }))
}
