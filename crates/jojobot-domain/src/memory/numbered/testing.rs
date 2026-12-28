//! What only the cases call.

use super::*;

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
                .find(|e| e.id == holder.handle)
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
