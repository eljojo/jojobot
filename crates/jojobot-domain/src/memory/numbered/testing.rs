//! What only the cases call.

use std::collections::BTreeMap;

use super::*;
use crate::memory::{Entity, FormerHandle};

/// **Every `<collection>/<N>` handle, as a former handle**: each numbered
/// member answers to the handle its number makes, through the same second tier
/// a renamed thing answers to its old name through, so every place that
/// resolves a handle resolves these with no code of its own (rule 498). They
/// are derived on every read and stored nowhere, so a number that moves takes
/// its handle with it, and a pointer, which holds a permanent id, never holds
/// one.
pub fn derived_formers(
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
) -> Vec<FormerHandle> {
    let mut derived = Vec::new();
    for collection in entities {
        let Some(scope) = collection_of(&collection.id, entities, fields, &BTreeSet::new()) else {
            continue;
        };
        for handle in scope.handles() {
            let Some((_, number)) = numbered_handle(&handle) else {
                continue;
            };
            let Some(holder) = scope.holder_of(number) else {
                continue;
            };
            let Some(badge) = entities
                .iter()
                .find(|e| e.id == holder.thing)
                .and_then(|e| e.badge.clone())
            else {
                continue;
            };
            derived.push(FormerHandle {
                former: handle,
                badge,
                changed_at: NUMBERED_DAY,
            });
        }
    }
    derived
}

/// **Resolve a handle through the names a store keeps**, `resolve_handle`'s
/// one body: a direct match wins, then the handle's own rename history and the
/// handles the held numbers make.
pub(in crate::memory) fn resolve_through<'a>(
    id: &EntityId,
    known: &'a [Entity],
    former: &[FormerHandle],
) -> Option<&'a Entity> {
    resolve_walk(id, &|id| match known.iter().find(|e| &e.id == id) {
        Some(direct) => Some(direct),
        None => {
            let held = former.iter().find(|f| &f.former == id)?;
            known.iter().find(|e| e.badge.as_ref() == Some(&held.badge))
        }
    })
}

/// **A chain of numbers read through every collection it passes**, over a store's
/// own one-step lookup `flat` (a direct name, then a former handle or a held
/// number): `outer/2/5` is member 5 of the collection that member 2 of `outer`
/// is, so the prefix is resolved first and the number is read in its scope, the
/// way `recall` reads a subject. **The prefix is resolved by the same walk**, so
/// a collection that was renamed answers to its old handle and a number through
/// it still finds the member; a prefix that names nothing, or a handle that holds
/// no number, ends the walk. A store that keeps its names another way passes
/// its own `flat` and gets the same policy.
pub fn resolve_walk<'a>(
    id: &EntityId,
    flat: &dyn Fn(&EntityId) -> Option<&'a Entity>,
) -> Option<&'a Entity> {
    if let Some(found) = flat(id) {
        return Some(found);
    }
    let (outer, number) = numbered_handle(id)?;
    let inner = resolve_walk(&outer, flat)?;
    flat(&EntityId(format!("{}/{number}", inner.id)))
}

/// **Every descendant of `root`, however deep**, by the parent pointers. Merged
/// things are not members: a merge appends an event and moves no row, and the
/// survivor serves what the folded thing held, so the folded thing's own number
/// is held by the survivor or by nobody ([`refuses_numbering`] asks which). A
/// cycle in the pointers ends the walk rather than looping.
pub fn descendants<'a>(root: &EntityId, entities: &'a [Entity]) -> Vec<&'a Entity> {
    below(root, entities)
}

fn below<'a>(root: &EntityId, entities: &'a [Entity]) -> Vec<&'a Entity> {
    let mut found: Vec<&Entity> = Vec::new();
    let mut seen: BTreeSet<&EntityId> = BTreeSet::from([root]);
    let mut frontier: Vec<&EntityId> = vec![root];
    while let Some(parent) = frontier.pop() {
        for entity in entities
            .iter()
            .filter(|e| e.parent.as_ref() == Some(parent) && e.merged_into.is_none())
        {
            if seen.insert(&entity.id) {
                found.push(entity);
                frontier.push(&entity.id);
            }
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The numbered collection a thing is, if its fields name a numbering key.
pub fn collection_of(
    collection: &EntityId,
    entities: &[Entity],
    fields: &BTreeMap<EntityId, BTreeMap<String, String>>,
    issued: &BTreeSet<u64>,
) -> Option<Numbered> {
    let key = fields.get(collection)?.get(NUMBERS_BY)?.trim();
    if key.is_empty() {
        return None;
    }
    let members: Vec<Member> = descendants(collection, entities)
        .into_iter()
        .map(|entity| Member {
            thing: entity.id.clone(),
            value: fields
                .get(&entity.id)
                .and_then(|held| held.get(key))
                .cloned(),
        })
        .collect();
    let held: BTreeSet<u64> = members
        .iter()
        .filter_map(|member| member.value.as_deref().and_then(whole_number))
        .collect();
    Some(Numbered {
        collection: collection.clone(),
        key: key.to_string(),
        members,
        issued: issued.clone(),
        withdrawn: issued.difference(&held).copied().collect(),
    })
}

/// What a read of a numbered collection adds: the key and the number the next
/// member takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbering {
    /// The key the members are numbered by.
    pub key: String,
    /// The largest number held, archived included, plus one.
    pub next_number: u64,
}

impl<M> From<&Numbered<M>> for Numbering {
    fn from(scope: &Numbered<M>) -> Self {
        Numbering {
            key: scope.key.clone(),
            next_number: scope.next(),
        }
    }
}

/// The day every derived former handle carries. **No rename happened**: the
/// entry exists because a member holds a number, and moves when the number does.
const NUMBERED_DAY: jiff::civil::Date = jiff::civil::date(1970, 1, 1);

impl Numbered {
    /// The handle a member holding `number` answers to through this collection.
    pub fn handle_for(&self, number: u64) -> EntityId {
        EntityId(format!("{}/{number}", self.collection))
    }

    /// **The handles of the members that hold a number**, in number order, as
    /// `<collection>/<N>` — what a miss offers instead of a guess.
    pub fn handles(&self) -> Vec<EntityId> {
        let mut numbers: Vec<u64> = self.held().collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers.into_iter().map(|n| self.handle_for(n)).collect()
    }
}
