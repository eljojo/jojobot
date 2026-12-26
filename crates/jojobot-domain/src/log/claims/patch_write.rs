//! **The admission of an edit, decided over the claims State and committed by the
//! caller**, as [`capture_write`](super::capture_write) decides a capture. The door is
//! filled and [`prepare_patch_sized`] decides. What it admits comes back as events;
//! the caller appends them as one batch through the
//! [`FamilyPort`](crate::log::projection::FamilyPort). Nothing is read from the store before or after.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;

use super::capture_write::{Staged, StateView, request_of_fact, stage};
use super::job::{self, CaptureJob};
use super::{
    ClaimEvent, Door, PatchRequest, Route, prepare_account_after_edit, prepare_patch_sized,
    retraction_account,
};
use crate::actor::Actor;
use crate::log::{RecordId, RunId};
use crate::memory::{EntityId, FactAddress, FactPatch, MemoryError, RETRACTS};

/// **The request of an edit**, with its door. `runs` names the bot each run belongs
/// to, as the sessions say; a run no bot is named for is judged by the bot the first
/// write of its claims names.
pub fn request_of(
    address: &FactAddress,
    patch: FactPatch,
    caller: &EntityId,
    runs: BTreeMap<RunId, EntityId>,
) -> PatchRequest {
    let door = Door {
        actor: job::current().map_or_else(|| Actor::Bot(caller.clone()), |job| job.actor),
        owned_keys: Default::default(),
        owner_revoked: false,
        measures: Default::default(),
        runs,
        run: patch.session.clone().map(RunId),
        aged_before: patch.aged_before,
        creating: false,
    };
    PatchRequest {
        address: address.to_string(),
        patch,
        door,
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
/// claim.
pub fn landed_of(address: &FactAddress) -> String {
    crate::request::claim_landed(&address.to_string(), None)
}

/// **The record an edit revises**, and the day a claim the batch must write is dated.
fn revised(admitted: &[ClaimEvent]) -> Option<(&RecordId, Date)> {
    admitted.iter().find_map(|event| match event {
        ClaimEvent::RecordRevised { record, claim } => Some((record, claim.recorded_at)),
        _ => None,
    })
}

/// **What an edit admitted**: the events and the record it revised.
pub struct Patched {
    pub staged: Staged,
    pub edited: RecordId,
}

/// **Decide the edit of the claim at `address`.** A refusal stages nothing.
pub fn admit_patch(
    view: &impl StateView,
    request: PatchRequest,
    at: Timestamp,
) -> Result<Patched, MemoryError> {
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    let mut edited = None;
    let size = job::current().map(|job| job.size);
    let staged = stage(view, &actor, run, at, |state, declared| {
        let admitted = prepare_patch_sized(state, declared, &request, size.as_deref())?;
        let (record, day) = revised(&admitted).map_or_else(
            || (None, at.to_zoned(jiff::tz::TimeZone::UTC).date()),
            |(record, day)| (Some(record.clone()), day),
        );
        edited = record;
        Ok((admitted, day))
    })?;
    Ok(Patched {
        staged,
        edited: edited.expect("an admitted edit revises its claim"),
    })
}

/// **What an act admitted**: the records it wrote, beside the staged events.
pub struct Landed {
    pub staged: Staged,
    /// The record the edit revised: the claim edited, or the claim taken back.
    pub edited: RecordId,
    /// The account the retraction wrote.
    pub account: RecordId,
}

/// **Decide the taking-back of the claim at `address` and its account as one act.** The
/// edit is decided first, then the account over the State the edit leaves, so a refusal of
/// either adds nothing.
pub async fn admit_act(
    view: &impl StateView,
    mut request: PatchRequest,
    (reason, day): (Option<&str>, Date),
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Landed, MemoryError> {
    request.retraction = true;
    let (actor, run) = (request.door.actor.clone(), request.door.run.clone());
    let address = request.address.clone();
    let mut account = view.view(|state| {
        retraction_account(state, &address, reason, day).map_err(|refusal| refusal.error(state))
    })??;
    // A capture refuses the key that names the claim taken back: it is written beside the
    // claim, after the capture is decided.
    let taken_back = account
        .fields
        .remove(RETRACTS)
        .expect("an account names the claim it takes back");
    let mut account = request_of_fact(view, &account, job, at).await?;
    // The account is the engine's own record, under the writer of the call.
    account.route = Route::Engine;
    account.door.actor = actor.clone();
    account.door.run = run.clone();
    let mut edited = None;
    let staged = stage(view, &actor, run.clone(), at, |state, declared| {
        let mut admitted = prepare_patch_sized(state, declared, &request, Some(job.size.as_ref()))?;
        let record = revised(&admitted)
            .expect("an admitted edit revises its claim")
            .0
            .clone();
        // The account is judged over the State the edit leaves.
        let after =
            prepare_account_after_edit(state, declared, &admitted, at, &account, &taken_back)?;
        admitted.extend(after);
        edited = Some(record);
        Ok((admitted, account.draft.recorded_at))
    })?;
    Ok(Landed {
        staged,
        edited: edited.expect("an admitted edit revises its claim"),
        account: account.record.clone(),
    })
}
