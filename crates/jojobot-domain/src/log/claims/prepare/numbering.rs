//! Number admission over the State before and after the planned claim events.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{ObjectId, State};
use crate::memory::numbered::{EDITED, Member, Numbered, refuses_numbering};
use crate::memory::{EntityId, MemoryError, types::DeclaredType};

/// Members hold live values. The collection alone holds the issued record.
pub(in crate::log::claims) fn collection(
    state: &State,
    container: &ObjectId,
    key: &str,
) -> Numbered {
    collection_named(state, state, container, key)
}

fn collection_named(state: &State, names: &State, container: &ObjectId, key: &str) -> Numbered {
    let declared = state.declared_types_shared();
    let members = state.members_below(container).into_iter();
    let member = |member: ObjectId| Member {
        handle: names.called(&member),
        value: state.fields(&member, &declared).remove(key),
    };
    Numbered {
        collection: names.called(container),
        key: key.to_string(),
        members: members.map(member).collect(),
        issued: state.issued_numbers(container, key).collect(),
        withdrawn: state.issued_unheld(container, key),
    }
}

/// Compare one unchanged collection, and the key it numbers by, using the same names on both
/// sides of a rename.
pub(in crate::log::claims) fn compare(
    before: &State,
    after: &State,
    (container, key): &(ObjectId, String),
    touched: &[ObjectId],
    written: &BTreeMap<String, String>,
    way: &str,
) -> Option<MemoryError> {
    let old = collection(before, container, key);
    let new = (after.survivor(container) == container)
        .then(|| collection_named(after, before, container, key));
    let touched: BTreeSet<EntityId> = touched.iter().map(|object| before.called(object)).collect();
    let blank = if written
        .get(key)
        .is_some_and(|value| !crate::memory::types::holds_a_value(value))
    {
        touched.clone()
    } else {
        BTreeSet::new()
    };
    refuses_numbering(Some(&old), new.as_ref(), &touched, &blank, way)
}

/// A capture or edit can also change the collection's own numbering key.
pub(in crate::log::claims) fn refuses(
    before: &State,
    after: &State,
    home: &ObjectId,
    written: &BTreeMap<String, String>,
) -> Option<MemoryError> {
    if let Some(refused) = own_change(before, after, home) {
        return Some(refused);
    }
    for scope in &before.numbering_scopes(home) {
        if let Some(mut refused) = compare(
            before,
            after,
            scope,
            std::slice::from_ref(home),
            written,
            EDITED,
        ) {
            written_words(&mut refused, written, &before.declared_types_shared());
            return Some(refused);
        }
    }
    None
}

/// The subject's own numbering before and after, judged by the same question.
pub(super) fn own_change(before: &State, after: &State, home: &ObjectId) -> Option<MemoryError> {
    let (old_key, new_key) = (before.numbers_by(home), after.numbers_by(home));
    if old_key == new_key {
        return None;
    }
    let old = old_key.as_ref().map(|key| collection(before, home, key));
    let new = new_key
        .as_ref()
        .map(|key| collection_named(after, before, home, key));
    refuses_numbering(
        old.as_ref(),
        new.as_ref(),
        &BTreeSet::new(),
        &BTreeSet::new(),
        EDITED,
    )
}

// Only capture and edit call this path, and they touch this one subject.
// Moves, merges and declarations keep the value read from their after state.
fn written_words(
    refused: &mut MemoryError,
    written: &BTreeMap<String, String>,
    declared: &[DeclaredType],
) {
    use crate::memory::types::{Fold, fold_of, holds_a_value};
    if let MemoryError::NotANumber { key, value, .. } = refused
        && fold_of(key, declared) != Fold::Sum
        && let Some(raw) = written.get(key)
    {
        *value = if holds_a_value(raw) {
            raw.clone()
        } else {
            String::new()
        };
    }
}
