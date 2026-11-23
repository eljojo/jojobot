//! **The numbering decision of a capture, asked over the state.** The same
//! [`Reach`] the store builds inside its transaction, built here from the
//! folds, the parents and the numbers issued that the state holds, and judged
//! by the domain's one question, [`Reach::refuses`].
//!
//! The collections above the subject are judged as they stand, and a write that
//! makes the subject a collection (or numbers it by another key, or by none) is
//! judged as the collection it would become.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{ObjectId, State};
use super::{CaptureRequest, Refusal};
use crate::memory::numbered::{
    Change, Founding, KeyChange, Member, Numbered, Reach, numbering_change,
};
use crate::memory::{EntityId, MemoryError, types::DeclaredType};

fn handle(state: &State, object: &ObjectId) -> EntityId {
    state
        .handle_of(object)
        .unwrap_or_else(|| EntityId(object.0.clone()))
}

/// The capture view needs global reservations. A move uses
/// `collection_for_move` to keep each reservation with its member.
pub(super) fn collection(
    state: &State,
    declared: &[DeclaredType],
    container: &ObjectId,
    key: &str,
) -> Numbered {
    let mut members: Vec<Member> = state
        .members_below(container)
        .iter()
        .map(|member| Member {
            handle: handle(state, member),
            value: state.fields(member, declared).get(key).cloned(),
            retired: BTreeSet::new(),
        })
        .collect();
    members.push(Member {
        handle: handle(state, container),
        value: None,
        retired: state.issued_unheld(container, key),
    });
    Numbered {
        collection: handle(state, container),
        key: key.to_string(),
        members,
    }
}

/// **A container read as a collection numbering by `key`**: every object under
/// it with what it holds under the key. A number taken back stays with the
/// member that carried it; any unplaced issued number stays reserved at the root.
pub(super) fn collection_for_move(
    state: &State,
    declared: &[DeclaredType],
    container: &ObjectId,
    key: &str,
) -> Numbered {
    let fields = state
        .members_below(container)
        .iter()
        .map(|member| (handle(state, member), state.fields(member, declared)))
        .collect();
    let collection = handle(state, container);
    let all = state.listing();
    let retired =
        super::super::reads_handle::retired_numbers_in(state, container, &collection, key, &all);
    let unheld = state.issued_unheld(container, key);
    let mut scope = crate::memory::numbered::numbered_by(&collection, key, &all, &fields, &retired);
    let mut owned = BTreeSet::new();
    for member in &mut scope.members {
        // Held numbers use the live-value guard. The reserved set stays exactly
        // the set the State issued and nobody holds now.
        member.retired.retain(|number| unheld.contains(number));
        owned.extend(member.retired.iter().copied());
    }
    scope.members.push(Member {
        handle: collection,
        value: None,
        retired: unheld.difference(&owned).copied().collect(),
    });
    scope
}

/// The thing as it stands once the write has landed: what it holds now, with
/// the keys the write sets or computed laid over it. A blank value takes the
/// key off.
fn after_the_write(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut written = BTreeMap::new();
    for (key, value) in &request.fields {
        let key = key.trim();
        let reaches = request
            .sets
            .iter()
            .chain(&request.derived)
            .any(|k| k.trim() == key);
        if reaches {
            written.insert(key.to_string(), value.clone());
        }
    }
    // **Folded as the store folds it**, so a key declared a counter stands as the
    // total of its writes and not as the value this write sent.
    let id = crate::memory::FactId(request.record.0.clone());
    let after = crate::memory::stood_after_record(
        &state.key_writes(home),
        &crate::memory::NewRecord {
            id: &id,
            fields: &written,
            status: request.draft.status,
            provenance: request.draft.provenance,
            standing: request.draft.standing,
            note: request.draft.details.as_ref(),
            recorded_by: request.draft.app.as_ref(),
        },
        declared,
    );
    (after, written)
}

/// **The refusal the numbering decision gives a capture, if it gives one.**
pub(super) fn refuses(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    request: &CaptureRequest,
) -> Option<Refusal> {
    let held = state.fields(home, declared);
    let (after, written) = after_the_write(state, declared, home, request);
    judged(state, declared, home, &held, &after, &written)
}

/// **The refusal the numbering decision gives an edit**, over the thing's fold as
/// the edit leaves it and the fields the patch sets.
pub(super) fn refuses_an_edit(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    after: &BTreeMap<String, String>,
    patch: &crate::memory::FactPatch,
) -> Option<Refusal> {
    let held = state.fields(home, declared);
    judged(state, declared, home, &held, after, &patch.fields)
}

fn judged(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    held: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    written: &BTreeMap<String, String>,
) -> Option<Refusal> {
    let subject = handle(state, home);
    let mut reach = Reach::default();
    for (container, key) in state.numbering_scopes(home) {
        reach
            .scopes
            .push(collection(state, declared, &container, &key));
    }
    let now = state.numbers_by(home);
    let old = now
        .as_ref()
        .map(|key| collection(state, declared, home, key));
    match numbering_change(Some(held), after) {
        Some(KeyChange::By(key)) => reach.founded.push(Founding {
            old,
            new: Some(collection(state, declared, home, &key)),
        }),
        Some(KeyChange::Off) => reach.founded.push(Founding { old, new: None }),
        None => {}
    }
    let change = Change::of_capture(&subject, after, written);
    let refused = reach.refuses(&change)?;
    let container_of = |name: &str| {
        state
            .resolve(name)
            .cloned()
            .unwrap_or_else(|| ObjectId(name.to_string()))
    };
    Some(match refused {
        MemoryError::NumberTaken {
            collection,
            key,
            number,
            holder,
            next,
        } => Refusal::NumberHeld {
            container: container_of(&collection),
            key,
            number,
            holder: container_of(&holder),
            next,
        },
        MemoryError::NumberRetired {
            collection,
            key,
            number,
            next,
        } => Refusal::NumberRetired {
            container: container_of(&collection),
            key,
            number,
            next,
        },
        other => Refusal::Numbering(other),
    })
}
