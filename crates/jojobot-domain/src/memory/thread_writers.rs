//! **Who writes a thread, decided once** (rule 598).
//!
//! A thread's ceilings bind the bots that write into it, and a key is licensed
//! to a bot above one of them. A bot writes into a thread by keeping a thought
//! that draws a connection at it, or by writing one of its live records. Every
//! gate that asks who writes a thread asks here: the merge guard, the write that
//! widens a ceiling, and the lineage each store reads inside a write. Two answers
//! in two layers would let a refusal name a route its own gate then refuses.

use crate::memory::EntityId;

/// **The bots that write into a thread**: the ones that kept a thought in it,
/// then the ones that wrote one of its fills, each once. A bot that is archived
/// writes nothing, so a caller passes only the bots that stand.
pub fn thread_writers(thoughts: &[EntityId], fills: &[EntityId]) -> Vec<EntityId> {
    let mut writers: Vec<EntityId> = Vec::new();
    for bot in thoughts.iter().chain(fills) {
        if !writers.contains(bot) {
            writers.push(bot.clone());
        }
    }
    writers
}

/// **The bots above any of the writers**, from the chain above each, each once.
pub fn above_the_writers(chains: impl IntoIterator<Item = Vec<EntityId>>) -> Vec<EntityId> {
    let mut above: Vec<EntityId> = Vec::new();
    for bot in chains.into_iter().flatten() {
        if !above.contains(&bot) {
            above.push(bot);
        }
    }
    above
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(text: &str) -> EntityId {
        EntityId(text.into())
    }

    /// **Thoughts first, then fills, each bot once**; and the bots above them
    /// likewise.
    #[test]
    fn the_writers_are_the_thought_writers_then_the_fill_writers_each_once() {
        let writers = thread_writers(
            &[handle("bot:marge"), handle("bot:bart")],
            &[handle("bot:bart"), handle("bot:lisa")],
        );
        assert_eq!(
            writers,
            vec![handle("bot:marge"), handle("bot:bart"), handle("bot:lisa")]
        );
        assert_eq!(
            above_the_writers([
                vec![handle("bot:otto")],
                vec![handle("bot:otto"), handle("bot:patty")],
            ]),
            vec![handle("bot:otto"), handle("bot:patty")]
        );
        assert!(thread_writers(&[], &[]).is_empty());
    }
}
