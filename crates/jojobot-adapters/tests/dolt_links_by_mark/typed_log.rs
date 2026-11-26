use super::*;
use std::collections::BTreeMap;
use jojobot_domain::memory::{Edge, EdgeShape, Entity, EntityKind, Fact, FactPatch, Guarded, MemoryError, guard};

pub(super) struct Store {
    pub(super) writes: jojobot_domain::log::claims::Writes,
    pub(super) reads: jojobot_domain::log::claims::Reads,
}

fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

pub(super) async fn ensure(store: &Store, id: &EntityId) {
    let known = store.reads
        .list_entities(None)
        .await
        .expect("list_entities should succeed");
    if known.iter().any(|e| &e.id == id) {
        return;
    }
    // A rhythm or a promise is refused without a parent, so provisioning one
    // provisions the thing it is a loop on, or a promise about. The owner is a plain entity of the
    // fixture's own, which keeps the rule the store enforces out of the way
    // of cases that are about something else.
    let parent = if matches!(id.kind(), Some(EntityKind::RHYTHM | EntityKind::PROMISE)) {
        let owner = EntityId::new(EntityKind::THING, format!("{}-owner", id.slug()));
        if !known.iter().any(|e| e.id == owner) {
            add(
                store,
                NewEntity::new(owner.clone(), owner.slug(), "contract-fixture"),
            )
            .await;
        }
        Some(owner)
    } else {
        None
    };
    add(
        store,
        NewEntity {
            parent,
            ..NewEntity::new(id.clone(), id.slug(), "contract-fixture")
        },
    )
    .await;
}

/// Capture a fact the guard is expected to wave through — provisioning its
/// subject and any edge object first, because every write that names an
/// entity now requires one that exists.
pub(super) async fn capture(store: &Store, fact: NewFact) -> Fact {
    ensure(store, &fact.subject).await;
    if let Some(edge) = &fact.edge {
        ensure(store, &edge.object).await;
    }
    let subject = fact.subject.clone();
    store.writes
        .capture(fact)
        .await
        .expect("capture should succeed")
        .written()
        .unwrap_or_else(|| panic!("the guard must not block {subject}"))
}

/// Add an entity the guard is expected to wave through.
///
/// **A fixture's names are its slugs, so two fixtures of one family
/// (`contract-kind-promise-owner`, `contract-kind-promise-target`) share rare
/// words and the shared-word reason refuses the second.** That refusal is about
/// names a bot chose, and no case here is about it, so setup insists the way a
/// bot does: the token the refusal minted and a reason. A refusal for any other
/// reason still fails the case.
pub(super) async fn add(store: &Store, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let first = store.writes
        .add_entity(new.clone())
        .await
        .expect("add_entity should succeed");
    let written = match first {
        Guarded::Blocked {
            attempted,
            candidates,
        } if candidates
            .iter()
            .all(|m| m.reason == guard::MatchReason::SharedWord) =>
        {
            store.writes
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add_entity should succeed")
                .written()
        }
        other => other.written(),
    };
    written.unwrap_or_else(|| panic!("the guard must not block {id}"))
}

async fn decision_world(store: &Store) -> EntityId {
    let handles = ["topic:contract-ordinances-mention", "decision:contract-ordinance-mention-curfew", "decision:contract-ordinance-mention-parking", "decision:contract-ordinance-mention-leaves", "decision:contract-ordinance-mention-fireworks"];
    let name = "Typed ordinances";
    if store.reads.list_entities(None).await.expect("the store lists").iter().any(|entity| entity.id.as_str() == handles[0]) {
        return EntityId(handles[2].into());
    }
    let [collection, curfew, parking, leaves, fireworks] = handles.map(|h| EntityId(h.to_string()));
    add(
        store,
        NewEntity::new(collection.clone(), name, "contract-fixture"),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: BTreeMap::from([("numbers_by".to_string(), "number".to_string())]),
            ..NewFact::about(collection.clone(), "numbers its members", date(2026, 5, 1))
        }),
    )
    .await;
    for (id, title, number) in [
        (&curfew, "Curfew", "1"),
        (&parking, "Parking", "2"),
        (&leaves, "Leaf burning", "3"),
        (&fireworks, "Fireworks", "4"),
    ] {
        add(
            store,
            NewEntity {
                parent: Some(collection.clone()),
                ..NewEntity::new(id.clone(), format!("{title} of {name}"), "contract-fixture")
            },
        )
        .await;
        capture(
            store,
            state(NewFact {
                fields: BTreeMap::from([
                    ("number".to_string(), number.to_string()),
                    ("title".to_string(), title.to_string()),
                ]),
                ..NewFact::about(
                    id.clone(),
                    format!("{title} is ordinance {number}"),
                    date(2026, 5, 2),
                )
            }),
        )
        .await;
    }
    store.writes
        .archive_entity(&leaves, "repealed", None)
        .await
        .expect("archive ok");
    parking
}

struct World {
    holder: EntityId,
    decision: EntityId,
    venue: EntityId,
    venue_number: EntityId,
    guest: EntityId,
    guest_number: EntityId,
}

async fn world(store: &Store) -> World {
    let decision = decision_world(store).await;
    let id = |s: &str| EntityId(s.to_string());
    let w = World {
        holder: id("thing:contract-typed-holder"),
        decision,
        venue: id("place:contract-typed-venue"),
        venue_number: id("topic:contract-typed-venues/2"),
        guest: id("person:contract-typed-guest"),
        guest_number: id("place:contract-typed-guests/2"),
    };
    if store.reads
        .list_entities(None)
        .await
        .unwrap()
        .iter()
        .any(|e| e.id == w.holder)
    {
        return w;
    }
    for (collection, member, title) in [
        (id("topic:contract-typed-venues"), &w.venue, "Venue"),
        (id("place:contract-typed-guests"), &w.guest, "Guest"),
    ] {
        add(
            store,
            NewEntity::new(
                collection.clone(),
                format!("{title} collection"),
                "contract-fixture",
            ),
        )
        .await;
        capture(
            store,
            state(NewFact {
                fields: BTreeMap::from([("numbers_by".into(), "number".into())]),
                ..NewFact::about(collection.clone(), "numbers its members", date(2026, 5, 1))
            }),
        )
        .await;
        add(
            store,
            NewEntity {
                parent: Some(collection),
                ..NewEntity::new(member.clone(), title, "contract-fixture")
            },
        )
        .await;
        capture(
            store,
            state(NewFact {
                fields: BTreeMap::from([("number".into(), "2".into())]),
                ..NewFact::about(member.clone(), "holds number two", date(2026, 5, 2))
            }),
        )
        .await;
    }
    add(
        store,
        NewEntity::new(w.holder.clone(), "Typed holder", "contract-fixture"),
    )
    .await;
    w
}

fn visit(w: &World, object: &EntityId) -> NewFact {
    state(NewFact {
        edge: Some(Edge::new(EdgeShape::Location, object.clone())),
        fields: BTreeMap::from([("keeps".into(), w.decision.to_string())]),
        ..NewFact::about(w.holder.clone(), "visits the venue", date(2026, 6, 1))
    })
}

async fn location(store: &Store, edit: bool, inverse: bool) {
    let w = world(store).await;
    let control = capture(store, visit(&w, &w.venue)).await;
    assert_eq!(control.edge.as_ref().unwrap().object, w.venue);
    let before = store.reads.recall(&w.holder).await.unwrap();
    let object = if inverse {
        &w.guest_number
    } else {
        &w.venue_number
    };
    let result = if edit {
        store.writes
            .update_fact(
                &control.address(),
                FactPatch {
                    edge: Some(Edge::new(EdgeShape::Location, object.clone())),
                    ..Default::default()
                },
                &w.holder,
            )
            .await
    } else {
        store.writes.capture(visit(&w, object)).await
    };
    if inverse {
        assert!(
            matches!(result, Err(MemoryError::InvalidEdge(_))),
            "a place-prefixed collection cannot make its person member a place: {result:?}"
        );
        assert_eq!(
            store.reads.recall(&w.holder).await.unwrap(),
            before,
            "refusal changes no claim"
        );
    } else {
        let written = result
            .expect("a numbered location is answered")
            .written()
            .expect("the member is a place");
        assert_eq!(written.edge.as_ref().unwrap().object, w.venue);
        let held = store.reads.recall(&w.holder).await.unwrap();
        assert_eq!(
            held.iter()
                .find(|f| f.id == written.id)
                .unwrap()
                .edge
                .as_ref()
                .unwrap()
                .object,
            w.venue
        );
    }
}

pub(super) async fn b5_numbered_location_capture(store: &Store) {
    location(store, false, false).await;
}

pub(super) async fn b5_numbered_location_capture_refuses_a_person(store: &Store) {
    location(store, false, true).await;
}

pub(super) async fn b5_numbered_location_edit(store: &Store) {
    location(store, true, false).await;
}

pub(super) async fn b5_numbered_location_edit_refuses_a_person(store: &Store) {
    location(store, true, true).await;
}

pub(super) async fn run_all_typed_kinds(store: &Store) {
    b5_numbered_location_capture(store).await;
    b5_numbered_location_capture_refuses_a_person(store).await;
    b5_numbered_location_edit(store).await;
    b5_numbered_location_edit_refuses_a_person(store).await;
    b5_numbered_rename(store).await;
}

pub(super) async fn b5_numbered_rename(store: &Store) {
    let w = world(store).await;
    let first = EntityId("person:contract-typed-renamed".into());
    let last = EntityId("person:contract-typed-renamed-again".into());
    let claim = capture(
        store,
        state(NewFact {
            refs: vec![w.guest.clone()],
            fields: BTreeMap::from([("keeps".into(), w.decision.to_string())]),
            ..NewFact::about(
                w.holder.clone(),
                "the guest follows its number",
                date(2026, 6, 4),
            )
        }),
    )
    .await;
    let renamed = store.writes
        .rename_entity(
            &w.guest,
            &first,
            None,
            date(2026, 6, 5),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(renamed.id, first);
    let renamed = store.writes
        .rename_entity(
            &w.guest_number,
            &last,
            None,
            date(2026, 6, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("a number names its member, not a former handle")
        .written()
        .expect("the member is renamed");
    assert_eq!(renamed.id, last);
    let held = store.reads.recall(&w.holder).await.unwrap();
    assert_eq!(
        held.iter().find(|f| f.id == claim.id).unwrap().refs,
        vec![last.clone()]
    );
    let former = store.writes
        .rename_entity(
            &first,
            &w.guest,
            None,
            date(2026, 6, 7),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(former, Err(MemoryError::HandleMoved { .. })),
        "a literal former handle remains refused: {former:?}"
    );
    let missing = EntityId("place:contract-typed-guests/999".into());
    let missing = store.writes
        .rename_entity(
            &missing,
            &w.guest,
            None,
            date(2026, 6, 7),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(missing, Err(MemoryError::UnknownEntity { .. })),
        "an unheld number remains missing: {missing:?}"
    );
    assert_eq!(store.reads.recall(&w.holder).await.unwrap(), held);
}
