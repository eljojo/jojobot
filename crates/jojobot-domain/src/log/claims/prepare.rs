//! **Capture's admission, decided from the state alone.** [`prepare`] reads a
//! request and the [`State`], and answers with the events the capture writes or
//! the one refusal it meets. Pure: no store, no clock, nothing emitted, and the
//! state is not changed.
//!
//! **The order of refusal is part of the rule.** A request with two faults is
//! told the first, so a caller that fixes it meets the second. The order is:
//!
//! 1. the guards only the verb applies: a role's lease field, then a key
//!    jojobot writes itself (the stored due moment, the review stamp);
//! 2. the write alone: a setting with no value, a describing key set on a thing;
//! 3. the subject, then who may write the keys it holds (an app's owned keys,
//!    then a bot's guarded keys), then the edge's object, then the refs, then the objects a
//!    reference field names, then the claim the write is derived from;
//! 4. the number a container's member asks for, when another member holds it.
//!
//! The write is judged first because it needs no object: it is a fault of the
//! request, and a store that named a missing subject first would leave the
//! caller to find it after.

use std::collections::{BTreeMap, BTreeSet};

pub(in crate::log::claims) mod candidates;
pub(super) mod chart;
pub(super) mod kind;
pub(super) mod limits;
mod merge;
pub(super) mod numbering;
pub(super) mod patch;
mod rename;

use super::{ClaimEvent, ObjectId, State};
use crate::attention;
use crate::memory::{self, Edge, EntityId, MemoryError, NewFact, types::DeclaredType};
pub use limits::{BootFloor, BootSize, ClaimSize, PURPOSE_FILING_MAX, refuses_boot, widest_stamp};
pub use merge::{MergePlan, MergeRequest, merge_staged_events, prepare_merge};
pub use rename::{RenameInputs, RenameRequest, prepare_rename};

pub type Admitted = Vec<ClaimEvent>;

/// **A field value as it is stored**: every handle in it is written as the
/// permanent id of the thing it names, behind the mark, so a read serves the
/// handle the thing wears then and the value follows a rename or a reuse of the
/// handle. A declared reference key also takes the badge of a thing. Words that
/// name nothing are kept as written.
pub(super) fn marked_value(state: &State, value: &str, reference: bool) -> String {
    let kinds = state.kind_set();
    if !reference && memory::handles_in_value(&kinds, value).is_empty() {
        return value.to_string();
    }
    value
        .split(',')
        .map(|item| {
            let item = item.trim();
            let names_a_thing =
                memory::validate_subject_in(&kinds, &memory::EntityId(item.to_string())).is_ok()
                    || reference;
            match object_named(state, item) {
                Some(object) if names_a_thing => memory::marked_stored_handle(&object.0),
                _ => item.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// **The object a name answers to in a field's value**: the handle it wears, the
/// permanent id it is filed under, or a number held under a collection. A handle it
/// wore stays refused.
fn object_named(state: &State, name: &str) -> Option<ObjectId> {
    if let Some(object) = state.resolve(name) {
        return Some(object.clone());
    }
    let filed = ObjectId(name.to_string());
    if state.object(&filed).is_some() {
        return Some(state.survivor(&filed).clone());
    }
    let spelled = EntityId(name.to_string());
    memory::numbered::numbered_handle(&spelled)?;
    state
        .resolved_entity(&spelled)
        .and_then(|found| state.resolve(found.id.as_str()).cloned())
}

/// The object `name` names, or the refusal that tells the names it resembles.
pub(super) fn named(state: &State, name: &str) -> Result<ObjectId, MemoryError> {
    object_named(state, name).ok_or_else(|| MemoryError::Blocked {
        attempted: EntityId(name.to_string()),
        candidates: candidates::of(state, name),
    })
}

/// The reference keys of a write's fields, and the objects each key points at.
pub(super) type FieldLinks = (BTreeSet<String>, BTreeMap<String, Vec<ObjectId>>);

/// **The link decision (rule 646) over the fields a write sends**: a lone name
/// under a reference key must be the badge of a thing, and any other value names a
/// thing only through the handles it holds, whatever its key. Prose names nothing.
/// Answers the reference keys and the objects each key's value points at.
pub(super) fn field_links(
    state: &State,
    declared: &[DeclaredType],
    fields: &BTreeMap<String, String>,
) -> Result<FieldLinks, MemoryError> {
    for (name, refusal) in memory::lone_reference_names(fields, declared) {
        if object_named(state, name).is_none() {
            return Err(refusal);
        }
    }
    let reference_keys: BTreeSet<String> = memory::reference_field_values(fields, declared)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let mut targets: BTreeMap<String, Vec<ObjectId>> = BTreeMap::new();
    for (key, value) in fields {
        let mut named: Vec<String> = memory::handles_in_value(&state.kind_set(), value)
            .into_iter()
            .map(|handle| handle.to_string())
            .collect();
        // A reference key also takes the badge of a thing it holds.
        if reference_keys.contains(key) && named.is_empty() {
            named = value
                .split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| object_named(state, item).is_some())
                .collect();
        }
        for item in named {
            targets
                .entry(key.clone())
                .or_default()
                .push(self::named(state, &item)?);
        }
    }
    Ok((reference_keys, targets))
}

/// **The key a verb's capture sends that jojobot writes itself**, if it sends one:
/// the stored due moment or a bookkeeping key. A key the verb computed rides as
/// `derived` and is the verb's, not the caller's. The one place that says which
/// keys these are and who may send them (rule 498): the fake store asks it too.
pub fn server_written_key<'a>(
    fields: impl IntoIterator<Item = &'a String>,
    derived: &BTreeSet<String>,
) -> Option<String> {
    fields
        .into_iter()
        .map(|key| key.trim())
        .find(|key| {
            (*key == attention::DUE_ON || memory::review::SERVER_WRITTEN_KEYS.contains(key))
                && !derived.iter().any(|computed| computed.trim() == *key)
        })
        .map(str::to_string)
}

/// The error a caller reads when a verb's capture sends such a key.
pub fn server_written_error(key: &str) -> MemoryError {
    MemoryError::InvalidFact(format!("'{key}' is written by jojobot, not by a caller"))
}

/// The thing an edge points at, which exists and which the shape may point at.
pub(super) fn edge_named(state: &State, edge: &Edge) -> Result<(String, ObjectId), MemoryError> {
    memory::validate_edge_in(&state.kind_set(), edge)?;
    let object = named(state, edge.object.as_str())?;
    if let Some(handle) = state.handle_of(&object) {
        let found = Edge {
            shape: edge.shape,
            object: handle.clone(),
        };
        memory::validate_resolved_edge(&found, &handle)?;
    }
    Ok((edge.shape.to_string(), object))
}

/// **A write to a thing whose chain a merge loop damaged is refused**, by a capture and
/// by an edit alike: the damage is a person's to repair, and the answer names the
/// things in the loop (rule 130). `home` is the thing the write lands on.
pub(super) fn refuses_a_merge_loop(state: &State, home: &ObjectId) -> Option<MemoryError> {
    if !state.in_merge_damage(home) {
        return None;
    }
    let named = state.merge_damage_named(home);
    let among = named
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    Some(MemoryError::StoredDamage {
        what: format!("merge events lead back to where they began, among {among}"),
        things: named,
    })
}

/// **A key jojobot writes itself is not a caller's to send**, and neither is the end of a need
/// that a read works out from the other end.
pub(super) fn refuses_a_key_of_ours(fact: &NewFact) -> Option<MemoryError> {
    let sent = fact
        .fields
        .keys()
        .filter(|key| !fact.verb_labels.contains(*key));
    if let Some(key) = server_written_key(sent, &fact.derived) {
        return Some(server_written_error(&key));
    }
    let (needed_by, depends_on) = (memory::readiness::NEEDED_BY, memory::readiness::DEPENDS_ON);
    fact.fields
        .keys()
        .any(|key| key.trim() == needed_by)
        .then(|| {
            MemoryError::InvalidFact(format!(
                "{needed_by} is read from {depends_on} and not written: write {depends_on} on the \
             thing that needs this one. Release 10 takes this end."
            ))
        })
}

#[cfg(test)]
pub(super) use super::turn::{
    retraction_account,
    testing::{
        CaptureRequest, Door, Draft, Measures, PatchRequest, Route, handled, prepare,
        prepare_after_edit, prepare_patch, prepare_patch_sized, unknown,
    },
};
#[cfg(test)]
mod bag_tests;
#[cfg(test)]
mod chart_edit_tests;
#[cfg(test)]
mod citation_tests;
#[cfg(test)]
mod done_needs_tests;
#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod status_word_tests;
#[cfg(test)]
mod tests;
