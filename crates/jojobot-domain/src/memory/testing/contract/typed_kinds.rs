//! A numbered value has its member's kind, including under a narrowed reference.

use super::support::{add, capture, state, state_patch};
use super::*;
use crate::memory::testing::LogMemory;
use std::collections::BTreeMap;

struct World {
    holder: EntityId,
    decision: EntityId,
    decision_number: EntityId,
    venue: EntityId,
    venue_number: EntityId,
    guest: EntityId,
    guest_number: EntityId,
}

async fn world(store: &LogMemory) -> World {
    let (o, _) = super::typed_addresses::world(store).await;
    let id = |s: &str| EntityId(s.to_string());
    // The shipped decision kind narrows `narrows` to decisions; a caller cannot
    // declare a kind with keys of its own.
    let w = World {
        holder: o.curfew.clone(),
        decision: o.parking.clone(),
        decision_number: id("topic:contract-ordinances-mention/2"),
        venue: id("place:contract-typed-venue"),
        venue_number: id("topic:contract-typed-venues/2"),
        guest: id("person:contract-typed-guest"),
        guest_number: id("place:contract-typed-guests/2"),
    };
    if store
        .list_entities(None)
        .await
        .unwrap()
        .iter()
        .any(|e| e.id == w.venue)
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
    w
}

fn visit(w: &World, object: &EntityId) -> NewFact {
    state(NewFact {
        edge: Some(Edge::new(EdgeShape::Location, object.clone())),
        fields: BTreeMap::from([("narrows".into(), w.decision.to_string())]),
        ..NewFact::about(w.holder.clone(), "visits the venue", date(2026, 6, 1))
    })
}

async fn location(store: &LogMemory, edit: bool, inverse: bool) {
    let w = world(store).await;
    let control = capture(store, visit(&w, &w.venue)).await;
    assert_eq!(control.edge.as_ref().unwrap().object, w.venue);
    let before = store.recall(&w.holder).await.unwrap();
    let object = if inverse {
        &w.guest_number
    } else {
        &w.venue_number
    };
    let result = if edit {
        store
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
        store.capture(visit(&w, object)).await
    };
    if inverse {
        assert!(
            matches!(result, Err(MemoryError::InvalidEdge(_))),
            "a place-prefixed collection cannot make its person member a place: {result:?}"
        );
        assert_eq!(
            store.recall(&w.holder).await.unwrap(),
            before,
            "refusal changes no claim"
        );
    } else {
        let written = result
            .expect("a numbered location is answered")
            .written()
            .expect("the member is a place");
        assert_eq!(written.edge.as_ref().unwrap().object, w.venue);
        let held = store.recall(&w.holder).await.unwrap();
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

pub async fn b5_numbered_location_capture(store: &LogMemory) {
    location(store, false, false).await;
}

pub async fn b5_numbered_location_capture_refuses_a_person(store: &LogMemory) {
    location(store, false, true).await;
}

pub async fn b5_numbered_location_edit(store: &LogMemory) {
    location(store, true, false).await;
}

pub async fn b5_numbered_location_edit_refuses_a_person(store: &LogMemory) {
    location(store, true, true).await;
}

async fn reference(store: &LogMemory, edit: bool) {
    let w = world(store).await;
    let fields = |id: &EntityId| BTreeMap::from([("narrows".into(), id.to_string())]);
    let control = capture(
        store,
        state(NewFact {
            fields: fields(&w.decision),
            ..NewFact::about(
                w.holder.clone(),
                "narrows to the parking rule",
                date(2026, 6, 2),
            )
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
        store.capture(write(&w.decision_number)).await
    };
    let written = result
        .expect("the narrowed reference is answered")
        .written()
        .expect("the member is a decision");
    let before = store.recall(&w.holder).await.unwrap();
    assert_eq!(
        before.iter().find(|f| f.id == written.id).unwrap().fields["narrows"],
        w.decision.to_string()
    );
    let refused = if edit {
        store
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
        store.capture(write(&w.guest_number)).await
    };
    assert!(
        matches!(refused, Err(MemoryError::BreaksType { .. })),
        "a person member cannot satisfy reference:decision: {refused:?}"
    );
    assert_eq!(
        store.recall(&w.holder).await.unwrap(),
        before,
        "a wrong kind changes no claim"
    );
    assert_ne!(w.guest.kind(), w.decision.kind());
}

pub async fn b5_numbered_reference_capture(store: &LogMemory) {
    reference(store, false).await;
}

pub async fn b5_numbered_reference_edit(store: &LogMemory) {
    reference(store, true).await;
}

pub async fn run_all_typed_kinds(store: &LogMemory) {
    b5_numbered_location_capture(store).await;
    b5_numbered_location_capture_refuses_a_person(store).await;
    b5_numbered_location_edit(store).await;
    b5_numbered_location_edit_refuses_a_person(store).await;
    b5_numbered_reference_capture(store).await;
    b5_numbered_reference_edit(store).await;
    b5_numbered_rename(store).await;
}

pub async fn b5_numbered_rename(store: &LogMemory) {
    let w = world(store).await;
    let first = EntityId("person:contract-typed-renamed".into());
    let last = EntityId("person:contract-typed-renamed-again".into());
    let claim = capture(
        store,
        state(NewFact {
            refs: vec![w.guest.clone()],
            fields: BTreeMap::from([("narrows".into(), w.decision.to_string())]),
            ..NewFact::about(
                w.holder.clone(),
                "the guest follows its number",
                date(2026, 6, 4),
            )
        }),
    )
    .await;
    let renamed = store
        .rename_entity(
            &w.guest,
            &first,
            None,
            date(2026, 6, 5),
            crate::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(renamed.id, first);
    let renamed = store
        .rename_entity(
            &w.guest_number,
            &last,
            None,
            date(2026, 6, 6),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("a number names its member, not a former handle")
        .written()
        .expect("the member is renamed");
    assert_eq!(renamed.id, last);
    let held = store.recall(&w.holder).await.unwrap();
    assert_eq!(
        held.iter().find(|f| f.id == claim.id).unwrap().refs,
        vec![last.clone()]
    );
    let former = store
        .rename_entity(
            &first,
            &w.guest,
            None,
            date(2026, 6, 7),
            crate::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(former, Err(MemoryError::HandleMoved { .. })),
        "a literal former handle remains refused: {former:?}"
    );
    let missing = EntityId("place:contract-typed-guests/999".into());
    let missing = store
        .rename_entity(
            &missing,
            &w.guest,
            None,
            date(2026, 6, 7),
            crate::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(missing, Err(MemoryError::UnknownEntity { .. })),
        "an unheld number remains missing: {missing:?}"
    );
    assert_eq!(store.recall(&w.holder).await.unwrap(), held);
}
