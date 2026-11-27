use super::*;
use jojobot_domain::memory::{
    Edge, EdgeShape, Entity, EntityKind, Fact, FactPatch, Guarded, MemoryError, guard,
};
use std::collections::BTreeMap;

pub(super) struct Store {
    pub(super) writes: jojobot_domain::log::claims::Writes,
    pub(super) reads: jojobot_domain::log::claims::Reads,
}

fn state(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

pub(super) async fn ensure(store: &Store, id: &EntityId) {
    let known = store
        .reads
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
    store
        .writes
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
    let first = store
        .writes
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
            store
                .writes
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
    let handles = [
        "topic:contract-ordinances-mention",
        "decision:contract-ordinance-mention-curfew",
        "decision:contract-ordinance-mention-parking",
        "decision:contract-ordinance-mention-leaves",
        "decision:contract-ordinance-mention-fireworks",
    ];
    let name = "Typed ordinances";
    if store
        .reads
        .list_entities(None)
        .await
        .expect("the store lists")
        .iter()
        .any(|entity| entity.id.as_str() == handles[0])
    {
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
    store
        .writes
        .archive_entity(&leaves, "repealed", None)
        .await
        .expect("archive ok");
    parking
}

struct World {
    holder: EntityId,
    decision: EntityId,
    decision_number: EntityId,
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
        decision_number: id("topic:contract-ordinances-mention/2"),
        venue: id("place:contract-typed-venue"),
        venue_number: id("topic:contract-typed-venues/2"),
        guest: id("person:contract-typed-guest"),
        guest_number: id("place:contract-typed-guests/2"),
    };
    if store
        .reads
        .list_entities(None)
        .await
        .unwrap()
        .iter()
        .any(|e| e.id == w.holder)
    {
        return w;
    }
    store
        .writes
        .declare_type(
            DeclaredType::shipped(
                "thing",
                vec![Field::pointing_at("keeps", EntityKind::DECISION)],
            ),
            None,
        )
        .await
        .expect("a kind-narrowed reference declaration");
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
        store
            .writes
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

async fn reference(store: &Store, edit: bool) {
    let w = world(store).await;
    let fields = |id: &EntityId| BTreeMap::from([("keeps".into(), id.to_string())]);
    let control = capture(
        store,
        state(NewFact {
            fields: fields(&w.decision),
            ..NewFact::about(w.holder.clone(), "keeps the parking rule", date(2026, 6, 2))
        }),
    )
    .await;
    let write = |value: &EntityId| {
        state(NewFact {
            fields: fields(value),
            ..NewFact::about(w.holder.clone(), "keeps a numbered rule", date(2026, 6, 3))
        })
    };
    let result = if edit {
        store
            .writes
            .update_fact(
                &control.address(),
                state_patch(FactPatch {
                    fields: fields(&w.decision_number),
                    ..Default::default()
                }),
                &w.holder,
            )
            .await
    } else {
        store.writes.capture(write(&w.decision_number)).await
    };
    let written = result
        .expect("the narrowed reference is answered")
        .written()
        .expect("the member is a decision");
    let before = store.reads.recall(&w.holder).await.unwrap();
    assert_eq!(
        before.iter().find(|f| f.id == written.id).unwrap().fields["keeps"],
        w.decision.to_string()
    );
    let refused = if edit {
        store
            .writes
            .update_fact(
                &control.address(),
                state_patch(FactPatch {
                    fields: fields(&w.guest_number),
                    ..Default::default()
                }),
                &w.holder,
            )
            .await
    } else {
        store.writes.capture(write(&w.guest_number)).await
    };
    assert!(
        matches!(refused, Err(MemoryError::BreaksType { .. })),
        "a person member cannot satisfy reference:decision: {refused:?}"
    );
    assert_eq!(
        store.reads.recall(&w.holder).await.unwrap(),
        before,
        "a wrong kind changes no claim"
    );
    assert_ne!(w.guest.kind(), w.decision.kind());
}

pub(super) async fn b5_numbered_reference_capture(store: &Store) {
    reference(store, false).await;
}

pub(super) async fn b5_numbered_reference_edit(store: &Store) {
    reference(store, true).await;
}

pub(super) async fn run_all_typed_kinds(store: &Store) {
    b5_numbered_location_capture(store).await;
    b5_numbered_location_capture_refuses_a_person(store).await;
    b5_numbered_location_edit(store).await;
    b5_numbered_location_edit_refuses_a_person(store).await;
    b5_numbered_reference_capture(store).await;
    b5_numbered_reference_edit(store).await;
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
    let renamed = store
        .writes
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
    let renamed = store
        .writes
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
    let former = store
        .writes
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
    let missing = store
        .writes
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

fn state_patch(mut patch: FactPatch) -> FactPatch {
    patch.sets = patch.fields.keys().cloned().collect();
    patch
}

pub(super) async fn a_numbered_reference_keeps_both_existence_gates(store: &Store) {
    let parking = decision_world(store).await;
    let collection = EntityId("topic:contract-ordinances-mention".into());
    let author = EntityId("decision:contract-ordinance-mention-curfew".into());
    let fireworks = EntityId("decision:contract-ordinance-mention-fireworks".into());
    let numbered = |number: u64| EntityId(format!("{collection}/{number}"));
    store
        .writes
        .declare_type(
            DeclaredType::new(
                "typed-rule-keeper",
                vec![Field::new("keeps", ValueType::Reference)],
            ),
            None,
        )
        .await
        .unwrap();
    let mut addresses = Vec::new();
    for sets in [false, true] {
        let make = |value: String| {
            let fact = NewFact {
                fields: BTreeMap::from([("keeps".into(), value)]),
                ..NewFact::about(
                    author.clone(),
                    "keeps a numbered reference",
                    date(2026, 6, 8),
                )
            };
            if sets { state(fact) } else { fact }
        };
        let patch = |value: String| {
            let patch = FactPatch {
                fields: BTreeMap::from([("keeps".into(), value)]),
                ..Default::default()
            };
            if sets { state_patch(patch) } else { patch }
        };
        let written = store
            .writes
            .capture(make(numbered(2).to_string()))
            .await
            .unwrap()
            .written()
            .expect("a numbered reference passes the existence gate");
        let address = written.address();
        let read = store.reads.recall(&author).await.unwrap();
        let captured = read.iter().find(|fact| fact.address() == address).unwrap();
        assert_eq!(captured.fields["keeps"], parking.to_string());
        assert_eq!(captured.field_handles(), vec![parking.clone()]);
        assert_eq!(captured.sets.contains("keeps"), sets);
        store
            .writes
            .update_fact(&address, patch(numbered(4).to_string()), &author)
            .await
            .unwrap()
            .written()
            .expect("an edit accepts a numbered reference too");
        let before = store.reads.recall(&author).await.unwrap();
        let fields = store.reads.fields(&author).await.unwrap();
        let edited = before
            .iter()
            .find(|fact| fact.address() == address)
            .unwrap();
        assert_eq!(edited.fields["keeps"], fireworks.to_string());
        assert_eq!(edited.field_handles(), vec![fireworks.clone()]);
        assert_eq!(edited.sets.contains("keeps"), sets);
        let captured = store.writes.capture(make("dev7".into())).await;
        assert!(
            matches!(&captured, Err(MemoryError::InvalidFact(_))),
            "the numbered gate must not admit a lone unknown name: {captured:?}"
        );
        let edited = store
            .writes
            .update_fact(&address, patch("dev7".into()), &author)
            .await;
        assert!(
            matches!(&edited, Err(MemoryError::InvalidFact(_))),
            "an edit refuses the same lone unknown name: {edited:?}"
        );
        assert_eq!(store.reads.recall(&author).await.unwrap(), before);
        assert_eq!(store.reads.fields(&author).await.unwrap(), fields);
        addresses.push((sets, address));
    }
    let renamed = EntityId("decision:contract-ordinance-typed-moved".into());
    store
        .writes
        .rename_entity(
            &parking,
            &renamed,
            None,
            date(2026, 6, 9),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let before = store.reads.recall(&author).await.unwrap();
    let fields = store.reads.fields(&author).await.unwrap();
    for (sets, address) in addresses {
        let fact = NewFact {
            fields: BTreeMap::from([("keeps".into(), parking.to_string())]),
            ..NewFact::about(
                author.clone(),
                "names a former handle whole",
                date(2026, 6, 10),
            )
        };
        let captured = store
            .writes
            .capture(if sets { state(fact) } else { fact })
            .await
            .unwrap();
        assert!(
            matches!(&captured, Guarded::Blocked { attempted, .. } if attempted == &parking),
            "a former handle as the whole reference stays refused: {captured:?}"
        );
        let patch = FactPatch {
            fields: BTreeMap::from([("keeps".into(), parking.to_string())]),
            ..Default::default()
        };
        let patch = if sets { state_patch(patch) } else { patch };
        let edited = store
            .writes
            .update_fact(&address, patch, &author)
            .await
            .unwrap();
        assert!(
            matches!(&edited, Guarded::Blocked { attempted, .. } if attempted == &parking),
            "an edit refuses the former handle whole too: {edited:?}"
        );
        assert_eq!(store.reads.recall(&author).await.unwrap(), before);
        assert_eq!(store.reads.fields(&author).await.unwrap(), fields);
    }
}

fn other_caller() -> EntityId {
    EntityId("bot:sigma".into())
}

#[path = "link_leaves.rs"]
mod link_leaves;

pub(super) async fn run_all_links(store: &Store) {
    link_leaves::run_all_link_at_write(store).await;
}

pub(super) async fn run_mixed_history(store: &Store) {
    link_leaves::mixed_rename_reuse_and_merge_preserve_the_history(store).await;
}
