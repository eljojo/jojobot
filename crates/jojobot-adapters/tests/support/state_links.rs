//! **Who points at whom, read from the claims State** — the one read the cases
//! share in place of the link rows of the old store. Include it with
//! `#[path = "support/state_links.rs"] mod state_links;`.
//!
//! The State keeps no row per link: it keeps, for each thing, the things its
//! holding writes point at now. A case names the things it expects (`universe`)
//! and the helper answers which of them a link joins; a link to anything outside
//! the universe fails the read, so a stray link cannot hide.

use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::EntityId;

/// **The members of `universe` that `holder` points at now**, in the order the
/// universe lists them. A merged-away spelling answers as its survivor.
pub fn links_from(reads: &Reads, holder: &EntityId, universe: &[&EntityId]) -> Vec<EntityId> {
    joined(reads, holder, universe, |state, object| {
        state.links_from(object)
    })
}

/// **The members of `universe` that point at `target` now**, in the order the
/// universe lists them.
pub fn links_into(reads: &Reads, target: &EntityId, universe: &[&EntityId]) -> Vec<EntityId> {
    joined(reads, target, universe, |state, object| {
        state.links_into(object)
    })
}

fn joined(
    reads: &Reads,
    anchor: &EntityId,
    universe: &[&EntityId],
    direction: impl FnOnce(
        &jojobot_domain::log::claims::State,
        &jojobot_domain::log::ObjectId,
    ) -> std::collections::BTreeSet<jojobot_domain::log::ObjectId>,
) -> Vec<EntityId> {
    reads
        .at(|state| {
            let object = state
                .resolve(anchor.as_str())
                .unwrap_or_else(|| panic!("the State holds no thing for {anchor}"));
            let linked = direction(state, object);
            let named: Vec<(&EntityId, Option<&jojobot_domain::log::ObjectId>)> = universe
                .iter()
                .map(|handle| (*handle, state.resolve(handle.as_str())))
                .collect();
            let mut joined = Vec::new();
            for (handle, member) in &named {
                if member.is_some_and(|member| linked.contains(member)) {
                    joined.push((*handle).clone());
                }
            }
            assert_eq!(
                joined.len(),
                linked.len(),
                "{anchor} is joined to things outside the universe: {linked:?}",
            );
            joined
        })
        .expect("the State answers")
}
