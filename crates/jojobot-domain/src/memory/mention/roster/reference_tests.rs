//! Independent row-read oracle for the existing differential cases. Never served.

use super::*;
use crate::memory::Entity;

/// The list of every thing the store holds, with the numbering markers and the numbered
/// addresses these texts write: the answer the lookup by key is held to.
pub async fn roster_for_whole(
    memory: &crate::log::claims::Reads,
    texts: &[&str],
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    let mut known = render_roster(memory).await?;
    let kinds = crate::memory::kinds::KindSet::new(memory.declared_kinds());
    let addresses = numbered_addresses(&kinds, texts);
    if addresses.is_empty() {
        return Ok(known);
    }
    let former = memory.former_handles();
    for (collection, number) in addresses {
        let address = EntityId(format!("{collection}/{number}"));
        let Some(resolved) = crate::memory::testing::resolve_handle(&collection, &known, &former)
        else {
            continue;
        };
        let resolved_entity = resolved.clone();
        let resolved = resolved.id.clone();
        let held = memory.fields(&resolved)?;
        let Some(key) = held
            .get(crate::memory::numbered::NUMBERS_BY)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        // The collection numbers, so `/N` after it is a member address (held or
        // not) and never words.
        if !known.iter().any(|e| e.id == numbering_marker(&collection)) {
            known.push(Entity {
                id: numbering_marker(&collection),
                badge: None,
                ..resolved_entity
            });
        }
        let mut holder: Option<Entity> = None;
        // **Only real things hold a number.** A marker or an address entered earlier
        // is no thing the store knows, so it is never read for a number.
        for member in crate::memory::numbered::testing::descendants(&resolved, &known)
            .into_iter()
            .filter(|member| !is_synthetic(&member.id))
        {
            let value = memory.fields(&member.id)?;
            let held_value = value
                .get(&key)
                .and_then(|v| crate::memory::numbered::whole_number(v));
            if held_value == Some(number) {
                holder = Some(member.clone());
                break;
            }
        }
        if let Some(member) = holder
            && !known.iter().any(|held| held.id == address)
        {
            known.push(Entity {
                id: address,
                ..member
            });
        }
    }
    Ok(known)
}

/// **The roster a read renders over, and the one every write starts from**: what
/// exists, and each collection that numbers entered under its marker. A text a
/// write left as typed (a number nobody held) renders as unresolved only when the
/// roster says its collection numbers, so a reader has to know that too.
pub async fn render_roster(
    memory: &crate::log::claims::Reads,
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    let mut known = memory.list_entities(None)?;
    let numbering = memory.keys_holding(
        crate::memory::numbered::NUMBERS_BY,
        &crate::memory::filter::Test::NotEquals(String::new()),
        None,
    )?;
    for collection in numbering {
        if let Some(entity) = known.iter().find(|e| e.id == collection).cloned() {
            known.push(Entity {
                id: numbering_marker(&collection),
                badge: None,
                ..entity
            });
        }
    }
    Ok(known)
}

/// **The numbered addresses these texts write**, as the collection and the
/// number, each once. Text inside code is not read.
pub(super) fn numbered_addresses(
    kinds: &crate::memory::kinds::KindSet,
    texts: &[&str],
) -> Vec<(EntityId, u64)> {
    let mut found: Vec<(EntityId, u64)> = Vec::new();
    let joined = joined_pairs(texts);
    for text in texts
        .iter()
        .copied()
        .chain(joined.iter().map(String::as_str))
    {
        for handle in named(kinds, text) {
            if let Some(address) = crate::memory::numbered::numbered_handle(&handle)
                && !found.contains(&address)
            {
                found.push(address);
            }
        }
    }
    found
}

/// Whether an id is a numbering marker or a numbered address this list added.
fn is_synthetic(id: &EntityId) -> bool {
    id.as_str().ends_with("/#") || crate::memory::numbered::numbered_handle(id).is_some()
}
