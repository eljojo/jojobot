//! The full read the State's `keys_holding` is held to.

use crate::log::claims::Reads;
use crate::memory::filter::{Filter, Test};
use crate::memory::{EntityId, EntityKind, MemoryError};

/// **The ask of the full read for `keys_holding`.**
pub async fn holding_by_reading(
    store: &Reads,
    key: &str,
    test: &Test,
    kind: Option<EntityKind>,
) -> Result<Vec<EntityId>, MemoryError> {
    let leaf = Filter::leaf(Some(key), test.clone());
    let mut held = Vec::new();
    for entity in store.list_entities(kind).await? {
        if entity.browsable() && leaf.holds(&store.fields(&entity.id).await?) {
            held.push(entity.id);
        }
    }
    held.sort();
    Ok(held)
}
