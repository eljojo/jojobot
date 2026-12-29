//! **What an edit reads of the claim it changes**: where the claim is, the bag each of its keys is
//! held in, the marks it may name, and the body it is revised to. [`Turn`](super::super::turn::Turn)
//! lays the edit over the claim and asks every rule of the result.

use std::collections::BTreeMap;

use super::candidates;
use crate::log::claims::{ClaimBody, FieldValue, ObjectId, RecordId, State};
use crate::memory::{self, Fact, FactAddress, FactStatus, MemoryError, WriteClass};

/// The claim an address names, or the refusal of an address that names none. One that a merge left
/// where it was, and listed nowhere, is nobody's to edit.
pub(in crate::log::claims) fn located(
    state: &State,
    address: &str,
) -> Result<RecordId, MemoryError> {
    let named = FactAddress::parse(address).ok();
    if let Some(thing) = (named.as_ref()).and_then(|named| state.resolved_object(&named.home)) {
        state.writable(thing)?;
    }
    let named = named.and_then(|address| state.record_named(&address).cloned());
    named
        .filter(|record| state.has_served_address(record))
        .ok_or_else(|| unknown_claim(state, address))
}

/// **The refusal of an address that names no claim**, with what the caller may have meant. A thing
/// folded into another has its claims served by the survivor, so the refusal says where it went.
pub(in crate::log::claims) fn unknown_claim(state: &State, address: &str) -> MemoryError {
    let home = address.rsplit_once('#').map_or(address, |(home, _)| home);
    if let Some(moved) = state.already_merged(home) {
        return moved;
    }
    no_such_claim(state, address)
}

/// [`unknown_claim`] for a source, which lists the addresses that exist on a folded thing too.
pub(in crate::log::claims) fn no_such_claim(state: &State, address: &str) -> MemoryError {
    let home = address.rsplit_once('#').map_or(address, |(home, _)| home);
    let Some(object) = state.resolve(home) else {
        return MemoryError::UnknownEntity {
            attempted: home.to_string(),
            nearest: candidates::of(state, home),
        };
    };
    let handle = state
        .handle_of(object)
        .map_or_else(|| object.0.clone(), |handle| handle.0);
    let held = state.records_homed_on(object).into_iter();
    let nearest = held
        .filter_map(|id| state.records.get(id))
        .map(|held| format!("{handle}#{}", held.claim.label))
        .collect();
    memory::no_such_claim(address, nearest)
}

/// **The bag each key of a claim is held under now**: the class of the key's
/// newest write on the claim, for a key whose newest write did not take it off.
pub(in crate::log::claims) fn held_classes(
    state: &State,
    record: &RecordId,
) -> BTreeMap<String, WriteClass> {
    let mut held = BTreeMap::new();
    for (object, key) in state.streams_written_by(record) {
        let Some(write) = state.newest_write(record, &object, &key) else {
            continue;
        };
        if matches!(write.write, FieldValue::Set(_)) {
            held.insert(key.0.clone(), write.class);
        }
    }
    held
}

/// The claims a mark stands for: each exists, is another claim, and is no mark itself.
pub(in crate::log::claims) fn marked(
    state: &State,
    address: &FactAddress,
    record: &RecordId,
    named: &[FactAddress],
) -> Result<Vec<RecordId>, MemoryError> {
    let invalid = MemoryError::InvalidFact;
    let holders: Vec<FactAddress> = (state.all_records())
        .filter(|(_, other)| other.claim.status == FactStatus::Active)
        .filter(|(_, other)| other.claim.stands_for.contains(record))
        .filter_map(|(id, _)| state.fact(id).map(|fact| fact.address()))
        .collect();
    if let Some(refused) = memory::refuses_marking_a_source(address, &holders) {
        return Err(refused);
    }
    let source = |target: &FactAddress| {
        let id = located(state, &target.to_string())?;
        if id == *record {
            return Err(invalid(format!(
                "a record cannot be marked as standing for itself: {target} is its own address"
            )));
        }
        let stands = |held: &crate::log::claims::Record| !held.claim.stands_for.is_empty();
        if state.record(&id).is_some_and(stands) {
            return Err(invalid(format!(
                "{target} already stands for its own sources, so it cannot be folded into \
                 another mark: a shape may only name sources that are not themselves shapes"
            )));
        }
        Ok(id)
    };
    named.iter().map(source).collect()
}

/// **The claim as the edit leaves it**, over the claim the state holds: the
/// fields the patch changes, and the pointers it names, resolved.
pub(in crate::log::claims) fn revised(
    before: &ClaimBody,
    after: &Fact,
    edge: Option<(String, ObjectId)>,
    derived_from: Option<RecordId>,
    stands_for: Option<Vec<RecordId>>,
) -> ClaimBody {
    ClaimBody {
        content: after.content.clone(),
        details: after.details.clone(),
        provenance: after.provenance,
        standing: after.standing,
        status: after.status,
        recorded_at: after.recorded_at,
        attributes: after.attributes.clone(),
        receipt: after.receipt.clone(),
        edge: match (&after.edge, edge) {
            (None, _) => None,
            (Some(_), Some(named)) => Some(named),
            (Some(_), None) => before.edge.clone(),
        },
        derived_from: match (&after.derived_from, derived_from) {
            (None, _) => None,
            (Some(_), Some(named)) => Some(named),
            (Some(_), None) => before.derived_from.clone(),
        },
        stands_for: match (after.stands_for.is_empty(), stands_for) {
            (true, _) => Vec::new(),
            (false, Some(named)) => named,
            (false, None) => before.stands_for.clone(),
        },
        ..before.clone()
    }
}
