//! **A retraction, decided from the state alone.** A retraction is an archive of
//! the claim taken back and a dated account written beside it on the same thing.
//! [`retraction_account`] builds the account, which is the one part of it the
//! state must read; the archive is an edit of the claim, so
//! [`prepare_patch`](super::prepare_patch) decides it with every guard an edit
//! meets, and [`prepare_account_after_edit`] decides the account after it.

use jiff::civil::Date;

use super::{Admitted, CaptureRequest, Refusal, patch};
use crate::log::claims::{ClaimEvent, FieldValue, KeyId, State};
use crate::memory::types::DeclaredType;
use crate::memory::{self, NewFact, WriteClass};

/// **The account a retraction of the claim at `address` writes**, or the refusal
/// of a claim that cannot be taken back: one that names nothing, one already taken
/// back, one that is itself a retraction, a reason too long to be a claim.
pub fn retraction_account(
    state: &State,
    address: &str,
    reason: Option<&str>,
    date: Date,
) -> Result<NewFact, Refusal> {
    let record = patch::located(state, address)?;
    let target = state
        .fact(&record)
        .ok_or_else(|| Refusal::UnknownSourceClaim(address.to_string()))?;
    memory::retraction_of(&target, reason, date).map_err(Refusal::Invalid)
}

/// **The account written after the archive it follows**, over the State the archive
/// leaves. A capture refuses the key that names the claim taken back, since only
/// jojobot writes it, so `account` is the claim without it and the key is written
/// here, on the record, as one of its own fields.
pub fn prepare_account_after_edit(
    state: &State,
    declared: &[DeclaredType],
    edit: &[ClaimEvent],
    at: jiff::Timestamp,
    account: &CaptureRequest,
    taken_back: &str,
) -> Result<Admitted, Refusal> {
    let mut events = patch::prepare_after_edit(
        state,
        declared,
        edit,
        &account.door.actor,
        account.door.run.clone(),
        at,
        account,
    )?;
    let home = events.iter().find_map(|event| match event {
        ClaimEvent::RecordCreated { record, claim } if record == &account.record => {
            Some(claim.home.clone())
        }
        _ => None,
    });
    if let Some(home) = home {
        let key = KeyId(memory::RETRACTS.to_string());
        events.push(ClaimEvent::FieldWritten {
            record: account.record.clone(),
            ordinal: state.next_ordinal(&home, &key),
            subject: home,
            key,
            class: WriteClass::Own,
            write: FieldValue::Set(taken_back.to_string()),
            targets: Vec::new(),
        });
    }
    Ok(events)
}
