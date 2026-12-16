//! **Who holds a key, and in what order** — the two questions a store answers
//! about what things hold, without a caller reading every thing to find out.
//!
//! `keys_holding` asks which things hold a key such that one leaf's test passes.
//! `ordered_first_k` asks for the head of the things holding a key, in the order an
//! ordering of that key places them. The State answers each from what it keeps;
//! **the full read** ([`holding_by_reading`]) is the answer the State is held to.
//!
//! **Both answer from the fold of the thing's fields**, the same bag a key filter
//! and an ordering read, and through the same reading of a value
//! ([`filter::Leaf`](super::filter::Leaf) and [`Orderable`]): a value that is no
//! value of the type asked about does not match and has no place in the order.
//! Only things that stand in a default browse are answered (rule 292's index of
//! the keys a thing holds leaves out an archived thing, and so do these).

use super::filter::{Filter, Test};
use super::{EntityId, EntityKind, MemoryError};
use crate::log::claims::Reads;

/// **The head of an ordering.** The things holding a key whose value has a place
/// in the order, nearest the front first, and whether more stand behind them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrderedHead {
    /// The things at the front, each with the value it holds, as it is held.
    /// **At least `k` of them when that many are placed, and every thing that
    /// ties with the last**: a tie is placed by the order the caller's items came
    /// in, which this cannot know, so a tie is never cut.
    pub head: Vec<(EntityId, String)>,
    /// Whether things with a place in the order stand behind the head. False
    /// means the head is all of them.
    pub cut: bool,
}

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
