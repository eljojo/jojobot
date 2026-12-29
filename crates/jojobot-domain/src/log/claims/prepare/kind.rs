//! **A write is held to its subject's kind.** The write may not drop a thing
//! below the keys its kind requires, nor put a key a value the kind says the
//! key does not hold. Judged on the result: the thing's fields as they will
//! stand once the record lands, against the fields it holds now.

use std::collections::BTreeMap;

use super::{ObjectId, State};
use crate::memory::{
    self, EntityId, MemoryError,
    readiness::{DEPENDS_ON, Subject, Why, Work},
    types::{DeclaredType, Origin},
};

/// **What the write itself sent**, beside what the thing ends with.
pub(in crate::log::claims) struct Sent<'a> {
    pub said: &'a BTreeMap<String, String>,
    /// The write names a status that reaches the thing. Only such a write finishes work, so
    /// an archive that uncovers an old `done` lands.
    pub status_reaches: bool,
    pub overriding: Option<&'a memory::done_gate::Override>,
}

/// **The refusal a change of a thing's fields meets from its kind**, judged on the
/// fold before the write and the fold after it. `said` is the fold after with every
/// value the write sent laid over it, and it is asked only what each key may hold, in
/// either bag. What the thing keeps, loses or finishes is judged on `after` alone: a
/// sent value the saved thing does not hold cannot stand in for one it loses.
pub(in crate::log::claims) fn refuses_a_kind_change(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    sent: Sent,
) -> Option<MemoryError> {
    let Sent {
        said,
        status_reaches,
        overriding,
    } = sent;
    let kind = state.object(home)?.kind.0.clone();
    let keys = memory::kinds::keys_of(&kind);
    let governs: Vec<DeclaredType> = if keys.is_empty() {
        // **A kind a caller declared is governed by the schema the State holds for
        // it**: the type declared under the kind's own name, with its required keys
        // and the narrowing of its references. A kind the build ships with no keys
        // has no schema, and a type that shares its name is an ordinary type.
        if state
            .declared_kinds()
            .iter()
            .any(|(token, origin)| *token == kind && *origin == Origin::Declared)
        {
            declared
                .iter()
                .filter(|held| held.name == kind)
                .cloned()
                .collect()
        } else {
            Vec::new()
        }
    } else {
        vec![DeclaredType {
            name: kind.clone(),
            fields: keys,
            origin: Origin::Shipped,
            must: None,
        }]
    };
    // A reference to a numbered handle is judged by the kind of the thing it
    // names, so the handle it resolves to is handed to the guard.
    let mut resolved: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let held = [after, said];
    for (_, items) in held
        .into_iter()
        .flat_map(|fields| memory::reference_field_values(fields, declared))
    {
        for item in items {
            let id = EntityId(item);
            if memory::numbered::numbered_handle(&id).is_some()
                && let Some(handle) = state.resolved_entity(&id).map(|found| found.id)
            {
                resolved.insert(id, handle);
            }
        }
    }
    let mut hung = Vec::new();
    if status_reaches && memory::done_gate::moves_to_done(&kind, before, after) {
        for object in state.standing_objects() {
            let Some(body) = state.object(object) else {
                continue;
            };
            if body.kind.0 != "list"
                || body.archived
                || body
                    .parent
                    .as_ref()
                    .is_none_or(|parent| state.survivor(parent) != home)
            {
                continue;
            }
            let fields = state.fields_served(object, declared);
            let facts: Vec<_> = state
                .records_homed_on(object)
                .into_iter()
                .filter_map(|record| state.fact(record))
                .collect();
            hung.push((fields, facts));
        }
    }
    let lists: Vec<_> = hung
        .iter()
        .map(|(fields, facts)| memory::done_gate::HungList { fields, facts })
        .collect();
    let open = memory::done_gate::open_entries_of(&lists);
    let fits = |from, to, open: &[String]| {
        memory::guard_fit_resolved(&kind, from, to, &governs, &resolved, open)
    };
    // The sent values are asked first, so a refusal of one quotes it as the caller wrote it.
    if let Some(refused) = fits(after, said, &[])
        .and_then(|()| fits(before, after, &open))
        .err()
    {
        return Some(refused);
    }
    let held = after.get(DEPENDS_ON)?;
    // A promise ends by the key it holds, whatever the write names. Work ends by its status,
    // so only a write that moves the status is asked.
    let status = memory::kinds::STATUS;
    let asked = match memory::kinds::holds_columns(&kind) {
        true => status_reaches && before.get(status) != after.get(status),
        false => kind == "promise",
    };
    if !asked {
        return None;
    }
    let fields_of = |object: &ObjectId| state.fields_served(object, declared);
    let words = state.resolve(memory::INSTANCE_RECORD);
    let words = words.map(fields_of).unwrap_or_default();
    let met = |fields| memory::completion::is_met(&kind, fields, &words);
    if !met(after) || met(before) {
        return None;
    }
    let why_unmet = |name: &str| {
        let found = state.resolve(name);
        let found = found.and_then(|object| Some((object, state.object(object)?)));
        let Some((object, body)) = found else {
            return Some(Why::Dangling);
        };
        let subject = Subject {
            kind: &body.kind.0,
            fields: &fields_of(object),
            archived: body.archived,
        };
        Work::of(subject, &words).why
    };
    let unmet = memory::types::list_items(held)
        .into_iter()
        .filter_map(|name| {
            let words = match why_unmet(name)? {
                Why::Unfinished => "not finished",
                Why::Archived => "archived",
                Why::Dangling => "names nothing",
                Why::UnmappedStatus => "holds a status word that is not finished",
                // Waiting on a person is `waiting_on`.
                Why::Never => return None,
            };
            Some(format!("{name} ({words})"))
        })
        .collect();
    memory::done_gate::refusal_of_unmet_needs(state.handle_of(home)?.0, unmet, overriding)
}
