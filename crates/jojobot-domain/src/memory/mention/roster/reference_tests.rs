//! Independent row-read oracle for the existing differential cases. Never served.

use super::*;

/// The roster of every thing the store holds, and what a miss offers. The path of a
/// store that answers no scoped read and of a text that names something missing, and
/// the answer the scoped read is held to.
pub async fn roster_for_whole(
    memory: &crate::log::claims::Reads,
    texts: &[&str],
) -> Result<Roster, crate::memory::MemoryError> {
    let mut known = render_roster(memory).await?;
    let mut offers = Offers::new();
    let kinds = crate::memory::kinds::KindSet::new(memory.declared_kinds().await?);
    let addresses = numbered_addresses(&kinds, texts);
    if addresses.is_empty() {
        return Ok(Roster {
            known,
            offers,
            kinds,
        });
    }
    let former = memory.former_handles().await?;
    for (collection, number) in addresses {
        let address = EntityId(format!("{collection}/{number}"));
        let Some(resolved) = crate::memory::resolve_handle(&collection, &known, &former) else {
            continue;
        };
        let resolved_entity = resolved.clone();
        let resolved = resolved.id.clone();
        let held = memory.fields(&resolved).await?;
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
        let mut read_fields = std::collections::BTreeMap::new();
        // **Only real things hold a number.** A marker or an address entered earlier
        // is no thing the store knows, so it is never read for a number.
        for member in crate::memory::numbered::descendants(&resolved, &known)
            .into_iter()
            .filter(|member| !is_synthetic(&member.id))
        {
            let value = memory.fields(&member.id).await?;
            let held_value = value
                .get(&key)
                .and_then(|v| crate::memory::numbered::whole_number(v));
            read_fields.insert(member.id.clone(), value);
            if held_value == Some(number) {
                holder = Some(member.clone());
                break;
            }
        }
        if let Some(member) = holder {
            if !known.iter().any(|held| held.id == address) {
                known.push(Entity {
                    id: address,
                    ..member
                });
            }
        } else {
            // **A miss offers what the domain's one answer offers**
            // ([`crate::memory::numbered::nearest_numbers`]): the numbers the
            // collection holds, spelled as the text wrote the collection, which
            // may be a handle it wore.
            read_fields.insert(
                resolved.clone(),
                std::collections::BTreeMap::from([(
                    crate::memory::numbered::NUMBERS_BY.to_string(),
                    key.clone(),
                )]),
            );
            let real: Vec<Entity> = known
                .iter()
                .filter(|e| !is_synthetic(&e.id))
                .cloned()
                .collect();
            let asked = EntityId(format!("{resolved}/{number}"));
            let offered: Vec<_> =
                crate::memory::numbered::nearest_numbers(&asked, &real, &read_fields)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|offer| {
                        let (_, held) = crate::memory::numbered::numbered_handle(&offer.handle)?;
                        let handle = EntityId(format!("{collection}/{held}"));
                        Some(crate::memory::guard::EntityMatch { handle, ..offer })
                    })
                    .collect();
            if !offered.is_empty() {
                offers.push((address, offered));
            }
        }
    }
    Ok(Roster {
        known,
        offers,
        kinds,
    })
}

/// **The roster a read renders over, and the one every write starts from**: what
/// exists, and each collection that numbers entered under its marker. A text a
/// write left as typed (a number nobody held) renders as unresolved only when the
/// roster says its collection numbers, so a reader has to know that too.
pub async fn render_roster(
    memory: &crate::log::claims::Reads,
) -> Result<Vec<Entity>, crate::memory::MemoryError> {
    let mut known = memory.list_entities(None).await?;
    let numbering = memory
        .keys_holding(
            crate::memory::numbered::NUMBERS_BY,
            &crate::memory::filter::Test::NotEquals(String::new()),
            None,
        )
        .await?;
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

#[cfg(test)]
impl<const N: usize> From<[Entity; N]> for Roster {
    fn from(known: [Entity; N]) -> Self {
        Roster {
            known: known.into(),
            offers: Offers::new(),
            kinds: crate::memory::kinds::KindSet::shipped(),
        }
    }
}
