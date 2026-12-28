//! **A write is held to its subject's kind.** The write may not drop a thing
//! below the keys its kind requires, nor put a key a value the kind says the
//! key does not hold. Judged on the result: the thing's fields as they will
//! stand once the record lands, against the fields it holds now.

use std::collections::BTreeMap;

use super::{ObjectId, State};
use crate::memory::{
    self, EntityId, MemoryError,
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
    // A promise ends by the key it holds, whatever the write names.
    if (status_reaches || !memory::kinds::holds_columns(&kind))
        && memory::done_gate::finishes(&kind, before, after, &|| instance_of(state, declared))
    {
        return refuses_unmet_needs(state, declared, home, after, overriding);
    }
    None
}

/// **The instance's own fields**: what its status words mean. Empty when the State holds
/// no instance record.
fn instance_of(state: &State, declared: &[DeclaredType]) -> BTreeMap<String, String> {
    state
        .resolve(memory::INSTANCE_RECORD)
        .map(|object| state.fields_served(object, declared))
        .unwrap_or_default()
}

/// **The refusal of a write that finishes a thing while a need it holds is not met**,
/// naming each such need, read from the State. The write lands when the override carries
/// the token this refusal mints and a reason.
fn refuses_unmet_needs(
    state: &State,
    declared: &[DeclaredType],
    home: &ObjectId,
    after: &BTreeMap<String, String>,
    overriding: Option<&memory::done_gate::Override>,
) -> Option<MemoryError> {
    let held = after.get(memory::readiness::DEPENDS_ON)?;
    let held = state.serve_handles(held).unwrap_or_else(|| held.clone());
    let mut read = memory::done_gate::NeedsRead::default();
    for handle in memory::types::list_items(&held) {
        if let Some(object) = state.resolve(handle)
            && let Some(body) = state.object(object)
        {
            read.named.insert(
                handle.to_string(),
                (
                    body.kind.0.clone(),
                    state.fields_served(object, declared),
                    body.archived,
                ),
            );
        }
    }
    read.instance = instance_of(state, declared);
    let subject = state.handle_of(home)?.to_string();
    memory::done_gate::refusal_of_unmet_needs(&subject, &held, &read, overriding)
}
