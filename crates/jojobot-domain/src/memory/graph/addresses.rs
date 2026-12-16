//! Resolve the names of a selection before matching children against it.

use super::*;

pub(super) async fn parent(
    store: &Reads,
    sessions: &[DocScan],
    select: &Selection,
    entities: &[Entity],
    kind_listing: bool,
) -> Result<Option<EntityId>, MemoryError> {
    // **A parent that names nothing is refused the way a subject is**, with the
    // nearest handles, in the one place the handles of a selection are resolved.
    // An empty answer is for a real parent that holds nothing; for a misspelt one
    // it would read as "there is none", and a caller could not repair the typo
    // from it.
    //
    // **A kind's own listing is too small to screen a miss against**, so only a miss
    // asks for the whole one.
    let Some(parent) = &select.parent else {
        return Ok(None);
    };
    if let Some(found) = current(store, sessions, parent).await? {
        return Ok(Some(found));
    }
    let mut everything: Option<Vec<Entity>> = None;
    if kind_listing {
        let mut all = store.list_entities(None).await?;
        all.extend(sessions.iter().filter_map(|doc| doc.entity.clone()));
        everything = Some(all);
    }
    let screened = everything.as_deref().unwrap_or(entities);
    Err(unknown_entity(store, sessions, select, parent, screened)?)
}

/// **The handle a name answers to now**: a run answers to its own, and every other
/// name is resolved in the State. `None` when nothing ever answered to it.
pub(super) async fn current(
    store: &Reads,
    sessions: &[DocScan],
    name: &EntityId,
) -> Result<Option<EntityId>, MemoryError> {
    let mut runs = sessions.iter().filter_map(|doc| doc.entity.as_ref());
    if runs.any(|run| &run.id == name) {
        return Ok(Some(name.clone()));
    }
    Ok(store.resolve(name).await?.map(|(_, handle)| handle))
}
