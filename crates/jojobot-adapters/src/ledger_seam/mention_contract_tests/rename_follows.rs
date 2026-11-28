//! **A thing that moves is followed**: a mention, an edge, a ref and a reference-typed field
//! name it by the badge it wears, so a rename or a retype changes what a reader sees and no
//! stored text. The rename is the real verb, and the former handle is the one the State kept.

use jiff::civil::date;
use jojobot_domain::memory::graph;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, FactAddress, FactPatch, NewEntity, NewFact, Override, resolve_handle,
};

use super::{capture, ensure, other_caller, raw, served, state, world};
use crate::testing::log_harness::LogHarness;

async fn retype(harness: &LogHarness, from: &EntityId, to: &EntityId, day: jiff::civil::Date) {
    harness
        .writes
        .rename_entity(from, to, None, day, Override::none(), None)
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the destination");
}

/// 🚨 **A mention of a thing that moves renders as where it is now**, with nothing rewritten
/// anywhere: the stored claim carries neither spelling, so it is a pointer and not a
/// find-and-replace.
#[tokio::test]
async fn a_mention_follows_a_thing_that_is_rehandled() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-moved");
    let was = EntityId("thing:contract-mention-was".into());
    let now = EntityId("work:contract-mention-now".into());
    ensure(&harness, &author).await;
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "The Moved One", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let written = capture(
        &harness,
        NewFact::about(
            author.clone(),
            "the survey went out on @thing:contract-mention-was",
            date(2026, 4, 18),
        ),
    )
    .await;
    let before = served(&harness, &author, &written.address()).await.content;
    assert!(
        before.contains(was.as_str()),
        "the mention reads as the handle it was written with: {before}",
    );

    // A retype is a rename: the kind moves and the row is the same row.
    retype(&harness, &was, &now, date(2026, 4, 19)).await;

    let after = served(&harness, &author, &written.address()).await.content;
    assert!(
        after.contains(now.as_str()),
        "the mention did not follow the thing to its new handle: {after}",
    );
    assert!(
        !after.contains(was.as_str()),
        "the mention still reads as the handle nobody answers to: {after}",
    );
    let stored = raw(&harness, &written.address()).content;
    assert!(
        !stored.contains(now.as_str()) && !stored.contains(was.as_str()),
        "the stored claim was rewritten, so this is find-and-replace rather than a pointer: {stored}",
    );
    assert!(
        stored.contains(MARK),
        "the stored claim holds the mark: {stored}"
    );
}

/// 🚨 **A stale handle resolves through its own rename history, and a handle nothing ever
/// answered to still misses.** Both assertions in one read, because a resolver answering every
/// handle would pass the first alone.
#[tokio::test]
async fn a_stale_handle_resolves_through_its_rename_history() {
    let harness = world().await;
    let was = EntityId("thing:contract-former-handle-was".into());
    let now = EntityId("work:contract-former-handle-now".into());
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "The Renamed One", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    retype(&harness, &was, &now, date(2026, 4, 18)).await;

    let known = harness.reads.list_entities(None).await.expect("listed");
    let former = harness.reads.former_handles().await.expect("read");
    let resolved = resolve_handle(&was, &known, &former);
    assert_eq!(
        resolved.map(|e| &e.id),
        Some(&now),
        "the old handle did not resolve to the thing's current one: {resolved:?}",
    );
    let never = EntityId("person:contract-former-handle-never".into());
    assert_eq!(
        resolve_handle(&never, &known, &former),
        None,
        "a handle nothing ever answered to must stay a miss",
    );
}

/// 🚨 **An edge follows a rename, and nothing rewrites the claim to do it** (rule 268): the
/// edge's object is stored as the badge the entity wears. History serves the public handle,
/// a historical edge copied into a new claim reaches the same object, and archiving the
/// object leaves history and ordinary edges in agreement.
#[tokio::test]
async fn an_edge_follows_a_thing_that_is_rehandled() {
    let harness = world().await;
    let subject = EntityId::person("person:contract-edge-subject");
    let was = EntityId("thing:contract-edge-was".into());
    let now = EntityId("work:contract-edge-now".into());
    ensure(&harness, &subject).await;
    harness
        .writes
        .add_entity(NewEntity::new(
            was.clone(),
            "The Moved Object",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");

    let mut fact = NewFact::about(
        subject.clone(),
        "drew an edge at the moved object",
        date(2026, 4, 20),
    );
    fact.edge = Some(Edge::new(EdgeShape::About, was.clone()));
    let written = capture(&harness, fact).await;
    let before = served(&harness, &subject, &written.address()).await;
    assert_eq!(
        before.edge.map(|e| e.object),
        Some(was.clone()),
        "the edge reads as the handle it was drawn with",
    );
    let history = harness
        .reads
        .claim_history(&written.address())
        .await
        .expect("history reads");
    assert_eq!(
        history[0].edge.as_ref().map(|edge| &edge.object),
        Some(&was),
        "a historical edge must serve the public handle: {history:?}",
    );
    let mut copy = NewFact::about(
        subject.clone(),
        "copied a historical edge",
        date(2026, 4, 20),
    );
    copy.edge = history[0].edge.clone();
    assert_eq!(
        capture(&harness, copy)
            .await
            .edge
            .as_ref()
            .map(|edge| &edge.object),
        Some(&was),
        "copying the historical edge must reach the same object",
    );

    retype(&harness, &was, &now, date(2026, 4, 21)).await;

    let after = served(&harness, &subject, &written.address()).await;
    assert_eq!(
        after.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the edge did not follow the thing to its new handle: {after:?}",
    );
    let stored = raw(&harness, &written.address());
    assert_eq!(
        stored.edge.as_ref().map(|e| &e.object),
        Some(&now),
        "the State did not follow the rename: {stored:?}",
    );
    let history = harness
        .reads
        .claim_history(&written.address())
        .await
        .expect("history reads");
    assert_eq!(
        history[0].edge.as_ref().map(|edge| &edge.object),
        Some(&now),
        "a historical edge must follow the same rename: {history:?}",
    );
    harness
        .writes
        .archive_entity(&now, "no longer in scope", None)
        .await
        .expect("archive answers");
    let ordinary = served(&harness, &subject, &written.address()).await.edge;
    let history = harness
        .reads
        .claim_history(&written.address())
        .await
        .expect("history reads");
    assert_eq!(
        history[0].edge, ordinary,
        "archiving the object must leave history and ordinary edges in agreement: {history:?}",
    );
}

/// 🚨 **A ref follows a rehandled thing exactly as an edge does**, for the same reason: it is
/// stored as the badge, not the handle (rule 268).
#[tokio::test]
async fn a_ref_follows_a_thing_that_is_rehandled() {
    let harness = world().await;
    let subject = EntityId::person("person:contract-ref-subject");
    let was = EntityId("thing:contract-ref-was".into());
    let now = EntityId("work:contract-ref-now".into());
    ensure(&harness, &subject).await;
    harness
        .writes
        .add_entity(NewEntity::new(
            was.clone(),
            "The Referenced Object",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");

    let mut fact = NewFact::about(
        subject.clone(),
        "pointed at the referenced object",
        date(2026, 4, 21),
    );
    fact.refs = vec![was.clone()];
    let written = capture(&harness, fact).await;
    let before = served(&harness, &subject, &written.address()).await;
    assert_eq!(
        before.refs,
        vec![was.clone()],
        "the ref reads as the handle it was written with",
    );

    retype(&harness, &was, &now, date(2026, 4, 22)).await;

    let after = served(&harness, &subject, &written.address()).await;
    assert_eq!(
        after.refs,
        vec![now.clone()],
        "the ref did not follow the thing to its new handle: {after:?}",
    );
    let stored = raw(&harness, &written.address());
    assert_eq!(
        stored.refs,
        vec![now],
        "the State did not follow the rename: {stored:?}",
    );
}

/// 🚨 **A reference-typed field value resolves in THING scope exactly as it does in RECORD
/// scope, after a rename.** Paired in one read: found under today's handle, and NOT found
/// under the handle the query never sent, because "not found under the stale handle" passes
/// identically on a build that finds nothing at all.
#[tokio::test]
async fn a_reference_typed_field_value_resolves_in_thing_scope_after_a_rename() {
    let harness = world().await;
    harness
        .writes
        .declare_type(
            DeclaredType::new(
                "contract-scope-pet",
                vec![Field::new("owner", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");

    let was = EntityId::person("person:contract-scope-owner-was");
    harness
        .writes
        .add_entity(NewEntity::new(was.clone(), "The Old Owner", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    let pet = EntityId("pet:contract-scope-pet".into());
    harness
        .writes
        .add_entity(NewEntity::new(pet.clone(), "The Pet", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");
    capture(
        &harness,
        state(NewFact {
            fields: [("owner".to_string(), was.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(pet.clone(), "belongs to its owner", date(2026, 7, 1))
        }),
    )
    .await;

    let now = EntityId::person("person:contract-scope-owner-now");
    retype(&harness, &was, &now, date(2026, 7, 2)).await;

    let query = |value: &str| graph::GraphQuery {
        select: graph::Selection {
            fields: vec![graph::FieldFilter::holding("owner", value)],
            ..graph::Selection::default()
        },
        include: graph::Include {
            facts: false,
            prose: false,
            stood_for: false,
            counted: false,
            status: None,
        },
        follow: None,
        history: None,
        masked: Default::default(),
    };
    let found_by_new = graph::walk(&harness.reads, &[], &query(now.as_str()))
        .await
        .expect("a thing-scope filter on a reference key must resolve");
    assert_eq!(
        found_by_new
            .objects
            .iter()
            .map(|o| o.entity.id.clone())
            .collect::<Vec<_>>(),
        vec![pet.clone()],
        "the pet does not come back under today's owner handle, in thing scope: {found_by_new:?}",
    );
    let found_by_old = graph::walk(&harness.reads, &[], &query(was.as_str()))
        .await
        .expect("a thing-scope filter on a reference key must resolve");
    assert!(
        found_by_old.objects.is_empty(),
        "the pet still comes back under the owner's stale handle, in thing scope: {found_by_old:?}",
    );
}

/// 🚨 **A reference-typed LIST field is lowered to permanent ids on the way in and composed
/// back to today's handles on the way out**, so a caller that reads the served form and writes
/// it straight back changes nothing in storage. Paired: the served form resolves to real
/// handles, and the stored bytes are not that text.
#[tokio::test]
async fn a_reference_listing_field_is_lowered_and_a_served_write_back_does_not_touch_storage() {
    let harness = world().await;
    harness
        .writes
        .declare_type(
            DeclaredType::new(
                "contract-listed-pointer",
                vec![Field::listing("friends", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let alpha = EntityId::person("person:contract-listed-pointer-alpha");
    ensure(&harness, &alpha).await;
    let beta = EntityId::person("person:contract-listed-pointer-beta");
    ensure(&harness, &beta).await;
    let pet = EntityId("pet:contract-listed-pointer-pet".into());
    harness
        .writes
        .add_entity(NewEntity::new(
            pet.clone(),
            "The Listed Pointer Pet",
            "the roster",
        ))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");

    // Deliberately unusual spacing: no space after the comma, unlike the canonical `, ` a
    // composed read produces.
    let written = capture(
        &harness,
        state(NewFact {
            fields: [("friends".to_string(), format!("{alpha},{beta}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(pet.clone(), "made two friends", date(2026, 8, 1))
        }),
    )
    .await;
    let address = FactAddress::new(pet.clone(), written.id.clone());
    let stored_first = harness
        .reads
        .history(&pet, "friends")
        .await
        .expect("history answers")
        .into_iter()
        .find(|w| w.fact == address)
        .expect("the write is there")
        .value
        .expect("the field was set, not cleared");
    assert!(
        !stored_first.contains(':'),
        "the stored value still holds a plain handle rather than a permanent id: {stored_first}",
    );
    let served_value = harness
        .reads
        .fields(&pet)
        .await
        .expect("fields answers")
        .get("friends")
        .cloned()
        .expect("the key is held");
    assert!(
        served_value.contains(alpha.as_str()) && served_value.contains(beta.as_str()),
        "the served form did not compose back to today's handles: {served_value}",
    );

    // The unedited write-back: exactly what was just read, sent straight into an edit.
    harness
        .writes
        .update_fact(
            &address,
            {
                let mut patch = FactPatch {
                    fields: [("friends".to_string(), served_value)]
                        .into_iter()
                        .collect(),
                    ..FactPatch::default()
                };
                patch.sets = patch.fields.keys().cloned().collect();
                patch
            },
            &other_caller(),
        )
        .await
        .expect("the write-back answers")
        .written()
        .expect("nothing blocks the write-back");
    let stored_second = harness
        .reads
        .history(&pet, "friends")
        .await
        .expect("history answers")
        .into_iter()
        .last()
        .expect("a write landed")
        .value
        .expect("the field was set, not cleared");
    assert_eq!(
        stored_second, stored_first,
        "writing back the served form changed the stored bytes: {stored_first} -> {stored_second}",
    );
}
