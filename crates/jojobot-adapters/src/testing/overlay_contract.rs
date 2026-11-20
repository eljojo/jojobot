//! **The overlay cases, held to any store.** The unit case runs them over the
//! fake and the real-store suite runs them over Dolt, so a store that composed
//! the operator's name for a read and not for its own screen would fail here
//! (rule 234).

use std::collections::BTreeMap;

use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{
    Entity, EntityId, EntityKind, EntityPatch, Guarded, Memory, NewEntity,
};

/// **A record the build ships**: a view with one key.
pub fn shipped_record(slug: &str) -> Provision {
    shipped_record_as(slug, &format!("The {slug} view"))
}

/// **The same record under the name a later build gives it.**
pub fn shipped_record_as(slug: &str, name: &str) -> Provision {
    let id = EntityId::new(EntityKind::VIEW, slug);
    Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: id.clone(),
            kind: EntityKind::VIEW,
            name: name.to_string(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        BTreeMap::from([("selects".to_string(), "rhythm".to_string())]),
    )
}

/// What the build supplies in the overlay cases: two views.
pub fn supplied() -> Provisions {
    Provisions::new(vec![shipped_record("loops"), shipped_record("ready")])
}

/// The operator's own thing, which a supplied record's name may collide with.
pub async fn the_operators_own_view<M: Memory>(store: &M) {
    store
        .add_entity(NewEntity::new(
            EntityId("view:my-week".into()),
            "The week",
            "the operator",
        ))
        .await
        .expect("the operator's own view is created")
        .written()
        .expect("an empty board blocks nothing");
}

/// **The operator names a supplied record and gives it more names, and every
/// read shows it.** One update, then the reads that name a record (the
/// listing, the document, the scan the index ingests and the fields), the
/// screen a new creation faces and the screen a rename of a stored thing
/// faces, and the claim that carries the overlay. Paired with the record
/// before the update, which is the build's own.
pub async fn the_operator_names_a_supplied_record_and_every_read_shows_it<M: Memory>(over: &M) {
    let id = EntityId("view:loops".into());
    let before = over.list_entities(None).await.expect("lists");
    assert_eq!(
        before.iter().find(|e| e.id == id).map(|e| e.name.as_str()),
        Some("The loops view"),
        "before any update the record is the build's"
    );

    let written = over
        .update_entity(
            &id,
            EntityPatch {
                name: Some("Weekly rounds".into()),
                aliases: Some(vec!["Rounds".into()]),
                ..Default::default()
            },
        )
        .await
        .expect("a name and aliases on a supplied record answer");
    match written {
        Guarded::Written(entity) => {
            assert_eq!(entity.name, "Weekly rounds");
            assert_eq!(entity.aliases, vec!["Rounds".to_string()]);
            assert_eq!(entity.source, "jojobot", "source stays the build's");
        }
        other => panic!("the operator's name lands on a supplied record: {other:?}"),
    }

    let listed = over.list_entities(None).await.expect("lists");
    let there = listed.iter().find(|e| e.id == id).expect("still listed");
    assert_eq!(there.name, "Weekly rounds", "the listing shows it");
    assert_eq!(there.aliases, vec!["Rounds".to_string()]);
    let document = over
        .scan_entity(&id)
        .await
        .expect("scan_entity reads")
        .expect("the supplied record has a document");
    assert_eq!(document.title, "Weekly rounds", "the document's title");
    assert_eq!(
        document.entity.as_ref().map(|e| e.aliases.clone()),
        Some(vec!["Rounds".to_string()]),
        "the document's entity"
    );
    let scanned = over.scan().await.expect("scan reads");
    assert!(
        scanned.iter().any(|d| d
            .entity
            .as_ref()
            .is_some_and(|e| e.id == id && e.name == "Weekly rounds")),
        "the scan the index ingests carries it"
    );
    let held = over.fields(&id).await.expect("fields read");
    assert!(
        held.keys()
            .all(|key| !jojobot_domain::memory::owned::is_overlay_key(key)),
        "a reader never sees the keys the overlay is stored under: {held:?}"
    );
    assert_eq!(held.get("selects").map(String::as_str), Some("rhythm"));
    let backing = over.backing(&id).await.expect("backing reads");
    let ages = over.field_ages(&id).await.expect("ages read");
    assert!(
        backing
            .keys()
            .chain(ages.keys.keys())
            .all(|key| !jojobot_domain::memory::owned::is_overlay_key(key)),
        "no read of the fields shows the keys the overlay is stored under: {backing:?} {ages:?}"
    );
    assert_eq!(
        over.recall(&id).await.expect("recall reads").len(),
        1,
        "the overlay is one claim on the record"
    );

    // The near-miss screen reads the same names a listing does.
    let created = over
        .add_entity(jojobot_domain::memory::NewEntity::new(
            EntityId("view:rounds".into()),
            "Rounds",
            "the operator",
        ))
        .await
        .expect("a creation answers");
    assert!(
        matches!(created, Guarded::Blocked { ref candidates, .. } if candidates.iter().any(|c| c.handle == id)),
        "a new thing under the operator's alias is blocked, naming the record: {created:?}"
    );
    let old = over
        .add_entity(jojobot_domain::memory::NewEntity::new(
            EntityId("view:lantern".into()),
            "The loops view",
            "the operator",
        ))
        .await
        .expect("a creation answers");
    assert!(
        matches!(old, Guarded::Written(_)),
        "the shipped name no longer belongs to the record once the operator named it: {old:?}"
    );

    // The screen an edit of a stored thing faces reads the same names.
    let taken = over
        .update_entity(
            &EntityId("view:my-week".into()),
            EntityPatch {
                name: Some("Rounds".into()),
                ..Default::default()
            },
        )
        .await
        .expect("an edit answers");
    assert!(
        matches!(taken, Guarded::Blocked { ref candidates, .. } if candidates.iter().any(|c| c.handle == id)),
        "a stored thing renamed onto the operator's alias is blocked, naming the record: {taken:?}"
    );

    // A second update moves the name and leaves the aliases.
    over.update_entity(
        &id,
        EntityPatch {
            name: Some("Rounds weekly".into()),
            ..Default::default()
        },
    )
    .await
    .expect("answers")
    .written()
    .expect("lands");
    let again = over.list_entities(None).await.expect("lists");
    let there = again.iter().find(|e| e.id == id).expect("listed");
    assert_eq!(
        (there.name.as_str(), there.aliases.clone()),
        ("Rounds weekly", vec!["Rounds".to_string()])
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::testing::InMemoryMemory;

    /// **The fake holds the overlay contract**: the operator's name and aliases
    /// on a supplied record show in every read, over the claims State the
    /// supply reconcile filled.
    #[tokio::test]
    async fn the_operator_names_a_supplied_record_and_every_read_shows_it_over_the_fake() {
        let over = InMemoryMemory::booted().knowing(supplied());
        the_operators_own_view(&over).await;
        the_operator_names_a_supplied_record_and_every_read_shows_it(&over).await;
    }
}
