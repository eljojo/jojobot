//! Where a URL path and a handle path meet.
//!
//! **A handle is identity and a path is position.** They line up because
//! entities form a tree: an entity's ancestry, root first, spells a path, and
//! that path is its URL. Nothing here reads a store — it is arithmetic over
//! entities the caller already has, which is what makes it testable without one.

use std::collections::{HashMap, HashSet};

use jojobot_domain::memory::{Entity, EntityId, MemoryError};

/// The handles a URL path names, root first, or `None` when a segment is not a
/// handle at all.
///
/// **Shape only.** A well-shaped handle may still name nothing, and the two are
/// told apart where they are answered: "you mistyped it" and "there is no such
/// thing" are the same 404 to a browser but different sentences on the page.
pub fn segments(path: &str) -> Option<Vec<EntityId>> {
    let handles: Vec<EntityId> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| EntityId(segment.to_string()))
        .collect();
    if handles.is_empty() || handles.iter().any(|handle| handle.kind().is_none()) {
        return None;
    }
    Some(handles)
}

/// **The entity a mention in served text points at.** A numbered address no entity
/// answers to is text stored before numbered addresses existed: a handle followed
/// by words that happen to be a slash and a number. It points at the collection,
/// as it did then.
pub fn followed<'a>(
    handle: &EntityId,
    by_id: &HashMap<&EntityId, &'a Entity>,
) -> Option<&'a Entity> {
    by_id.get(handle).copied().or_else(|| {
        jojobot_domain::memory::numbered::numbered_handle(handle)
            .and_then(|(collection, _)| by_id.get(&collection).copied())
    })
}

/// **Where each of these things lives**, as a URL path. One nothing answers to is
/// not in the answer, and a failure to read is the caller's, never a shorter path.
pub async fn paths(
    queries: &jojobot_query_api::QueryHandle,
    things: &[EntityId],
) -> Result<HashMap<EntityId, String>, MemoryError> {
    let chains = queries
        .ancestries(&jojobot_domain::actor::Actor::Operator, things)
        .await?;
    Ok(chains
        .into_iter()
        .map(|(thing, chain)| {
            let spelled: Vec<&str> = chain.iter().map(EntityId::as_str).collect();
            (thing, format!("/{}/", spelled.join("/")))
        })
        .collect())
}

/// Where this entity actually lives, as a URL path with a trailing slash.
///
/// Walked from the child upward, because the pointer lives on the child and
/// that is the only place parentage is recorded.
///
/// **Bounded rather than trusting.** A parent chain is single-parent and fixed
/// at creation, so a cycle is unreachable through the write path — but this
/// reads whatever the store holds, and a page that hangs on a hand-edited
/// record is worse than one that shows a short path.
///
/// **The seen-handle check is the whole bound.** Every step appends a handle
/// the chain does not already hold, so the walk stops after the entities the
/// caller passed in, however they are wired. A depth limit behind it could only
/// fire on a chain of that many *distinct* ancestors — a real tree, whose real
/// path it would cut short and call a loop.
///
/// The check is a set beside the chain, not a scan of it: this runs once per
/// entity in a listing, and a scan per step makes the page quadratic in the
/// depth of the deepest ancestry it holds.
pub fn canonical_path(entity: &Entity, by_id: &HashMap<&EntityId, &Entity>) -> String {
    let mut chain = vec![entity.id.as_str()];
    let mut seen: HashSet<&str> = HashSet::from([entity.id.as_str()]);
    let mut walker = entity;
    while let Some(parent) = walker
        .parent
        .as_ref()
        .and_then(|parent| by_id.get(parent).copied())
    {
        if !seen.insert(parent.id.as_str()) {
            break;
        }
        chain.push(parent.id.as_str());
        walker = parent;
    }
    chain.reverse();
    format!("/{}/", chain.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::{Boot, EntityKind};

    fn entity(id: &str, parent: Option<&str>) -> Entity {
        // These pure entity fixtures parse the shipped kinds; no store is read.
        jojobot_domain::memory::kinds::intern_declared(
            jojobot_domain::memory::kinds::SHIPPED.iter().copied(),
        );
        let id = EntityId(id.to_string());
        Entity {
            folded_names: Vec::new(),
            kind: id.kind().expect("a fixture handle names its kind"),
            name: id.as_str().to_string(),
            id,
            aliases: Vec::new(),
            source: "a test".to_string(),
            crm: None,
            parent: parent.map(|p| EntityId(p.to_string())),
            boot: Boot::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }
    }

    #[test]
    fn a_path_is_handles_and_nothing_else() {
        // **The set is this case's subject, not its setup.** What makes
        // `/not-a-handle/` name nothing is that its first segment carries no
        // kind the set holds, so the answer below is a statement about the
        // loaded set as much as about the path grammar.
        assert_eq!(
            segments("/person:alpha/topic:widgets/"),
            Some(vec![
                EntityId("person:alpha".into()),
                EntityId("topic:widgets".into())
            ])
        );
        // A segment naming no kind is not a handle, so it names nothing here.
        assert_eq!(segments("/not-a-handle/"), None);
        assert_eq!(segments("/person:alpha/nope/"), None);
        assert_eq!(segments("//"), None);
    }

    #[test]
    fn a_path_is_the_ancestry_root_first() {
        let root = entity("person:alpha", None);
        let child = entity("topic:widgets", Some("person:alpha"));
        let grandchild = entity("thing:sigma", Some("topic:widgets"));
        let by_id: HashMap<&EntityId, &Entity> = [&root, &child, &grandchild]
            .map(|e| (&e.id, e))
            .into_iter()
            .collect();

        assert_eq!(canonical_path(&root, &by_id), "/person:alpha/");
        assert_eq!(
            canonical_path(&grandchild, &by_id),
            "/person:alpha/topic:widgets/thing:sigma/"
        );
    }

    #[test]
    fn a_parent_chain_that_loops_stops_rather_than_hangs() {
        let one = entity("person:contract-x", Some("person:contract-y"));
        let two = entity("person:contract-y", Some("person:contract-x"));
        let by_id: HashMap<&EntityId, &Entity> =
            [&one, &two].map(|e| (&e.id, e)).into_iter().collect();

        // A record no write path can produce, and a page that hung on it would
        // be a worse answer than a short path.
        assert_eq!(
            canonical_path(&one, &by_id),
            "/person:contract-y/person:contract-x/"
        );
    }

    /// A rung of a chain too long to spell out — built through the constructor
    /// rather than written, so these indices are not handles in this source for
    /// the roster gate to read as names.
    fn step(n: usize) -> EntityId {
        EntityId::new(EntityKind::TOPIC, format!("step-{n:03}"))
    }

    /// `count` entities in one line, oldest first. `wrap` points the oldest at
    /// the newest, which closes the line into a loop no write path produces.
    fn line(count: usize, wrap: bool) -> Vec<Entity> {
        (0..count)
            .map(|n| {
                let parent = match n {
                    0 if wrap => Some(step(count - 1)),
                    0 => None,
                    _ => Some(step(n - 1)),
                };
                entity(step(n).as_str(), parent.as_ref().map(EntityId::as_str))
            })
            .collect()
    }

    fn by_id(entities: &[Entity]) -> HashMap<&EntityId, &Entity> {
        entities.iter().map(|e| (&e.id, e)).collect()
    }

    fn depth(path: &str) -> usize {
        path.split('/').filter(|s| !s.is_empty()).count()
    }

    /// **An ancestry deeper than any depth limit a cycle check would carry.**
    /// Such a limit fires only here — on a real chain, whose path it cuts to
    /// its last handles and then serves as the canonical one: a URL, and a
    /// heading, stating an ancestry the record does not have.
    #[test]
    fn a_deep_ancestry_keeps_every_handle() {
        let deep = line(70, false);
        let by_id = by_id(&deep);
        let path = canonical_path(deep.last().expect("70 entities"), &by_id);

        assert_eq!(depth(&path), 70, "every ancestor is a segment: {path}");
        assert!(path.starts_with(&format!("/{}/", step(0))), "{path}");
        assert!(path.ends_with(&format!("/{}/", step(69))), "{path}");
    }

    /// **The case the depth limit was supposed to be for, with it gone.** A
    /// loop longer than that limit still ends: the walk stops at the first
    /// handle it already holds, so the entities the caller passed in are its
    /// bound.
    #[test]
    fn a_loop_longer_than_the_old_depth_limit_still_ends() {
        let looped = line(70, true);
        let by_id = by_id(&looped);
        let path = canonical_path(&looped[0], &by_id);

        assert_eq!(depth(&path), 70, "each handle once, then it stops: {path}");
        assert!(path.ends_with(&format!("/{}/", step(0))), "{path}");
        // Counting the segments is not enough on its own: a walk that took a
        // handle twice and dropped another would count the same. What bounds
        // this walk is that no handle is ever revisited, so assert that.
        let walked: HashSet<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        assert_eq!(walked.len(), 70, "a handle was walked twice: {path}");
    }

    #[test]
    fn a_parent_that_is_not_there_ends_the_path() {
        // A handle pointing at nothing cannot be walked through, so the path
        // stops at the entity that has it rather than inventing a segment.
        let orphan = entity("topic:widgets", Some("person:contract-ghost"));
        let by_id: HashMap<&EntityId, &Entity> = [(&orphan.id, &orphan)].into_iter().collect();
        assert_eq!(canonical_path(&orphan, &by_id), "/topic:widgets/");
    }

    /// **A slash and a number no entity answers to points at the collection**, the
    /// way text stored before numbered addresses existed linked; a handle that is
    /// held points at itself. Paired with a handle whose collection is not here,
    /// which points at nothing.
    #[test]
    fn a_numbered_address_nothing_answers_to_points_at_its_collection() {
        let kettle = entity("thing:kettle", None);
        let by_id: HashMap<&EntityId, &Entity> = [(&kettle.id, &kettle)].into_iter().collect();
        let at = |handle: &str| followed(&EntityId(handle.to_string()), &by_id);
        assert_eq!(at("thing:kettle").map(|e| &e.id), Some(&kettle.id));
        assert_eq!(at("thing:kettle/2").map(|e| &e.id), Some(&kettle.id));
        assert!(at("person:alpha/2").is_none());
    }

    /// **The page links old badge-plus-number prose and leaves a fresh miss
    /// alone.** A number nobody held serves with its unresolved mark and is
    /// followed to nothing; the same words without the mark point at the
    /// collection. One anchor, around the second.
    #[test]
    fn the_page_links_old_prose_and_not_a_fresh_miss() {
        let alpha = entity("person:alpha", None);
        let by_id: HashMap<&EntityId, &Entity> = [(&alpha.id, &alpha)].into_iter().collect();
        let page = crate::pages::linkify(
            "see @person:alpha/999 (no such handle) and @person:alpha/2",
            &by_id,
        );
        assert_eq!(page.matches("<a href").count(), 1, "{page}");
        assert!(
            page.contains(">@person:alpha/2</a>") && page.contains("/999 (no such handle)"),
            "{page}"
        );
        assert!(!page.contains(">@person:alpha/999"), "{page}");
    }

    /// **Digits that are no whole number are words after a handle, and the handle
    /// still links.** A leading zero, a zero and a number too long to count end
    /// the mention at the slash, so the anchor is the collection's and the digits
    /// stay outside it. Paired with the number nobody held, which carries its
    /// unresolved mark and links nothing.
    #[test]
    fn the_page_links_the_handle_before_digits_that_are_no_number() {
        let alpha = entity("person:alpha", None);
        let by_id: HashMap<&EntityId, &Entity> = [(&alpha.id, &alpha)].into_iter().collect();
        for digits in ["007", "0", "99999999999999999999999"] {
            let page = crate::pages::linkify(&format!("see @person:alpha/{digits} now"), &by_id);
            assert_eq!(page.matches("<a href").count(), 1, "{page}");
            assert!(
                page.contains(">@person:alpha</a>/") && page.contains(&format!("/{digits} now")),
                "{page}"
            );
        }
        let miss = crate::pages::linkify("see @person:alpha/999 (no such handle) now", &by_id);
        assert_eq!(miss.matches("<a href").count(), 0, "{miss}");
    }
}
