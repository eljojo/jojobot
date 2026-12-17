use super::support::{add, capture, other_caller, state, state_patch};
use super::*;
use crate::memory::testing::LogMemory;
use std::collections::BTreeMap;

/// **A numbered collection and its members**, built the same way for every
/// case: a collection that numbers by `number`, three decisions numbered 1, 2
/// and 4, and a fourth, numbered 3, that has been archived. Handles are the
/// suite's own, so cases that share a store never meet.
pub(super) struct Ordinances {
    pub(super) collection: EntityId,
    pub(super) curfew: EntityId,
    pub(super) parking: EntityId,
    pub(super) fireworks: EntityId,
    pub(super) leaves: EntityId,
}

pub(super) async fn ordinances(store: &LogMemory, name: &str, handles: [&str; 5]) -> Ordinances {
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
        .archive_entity(&leaves, "repealed", None)
        .await
        .expect("archive ok");
    Ordinances {
        collection,
        curfew,
        parking,
        fireworks,
        leaves,
    }
}

pub(super) fn numbered(collection: &EntityId, number: u64) -> EntityId {
    EntityId(format!("{collection}/{number}"))
}

/// **A numbered collection holds its numbers as stored.** `<collection>/<N>`
/// reads the member holding N, an archived member's number still resolves, the
/// next number counts it, and the handles list says which numbers resolve. A
/// write the numbering refuses, by a capture or by an edit, leaves all of it as
/// it was; the next free number lands and moves the next. **The rules that
/// refuse are proven where they are decided** (`memory::numbered`, the capture,
/// edit, merge and move decisions, and the type declaration); this case proves
/// only what the store keeps.
pub async fn numbers_are_held_as_stored(store: &LogMemory) {
    let o = ordinances(
        store,
        "Town ordinances",
        [
            "topic:contract-ordinances-named",
            "decision:contract-ordinance-named-curfew",
            "decision:contract-ordinance-named-parking",
            "decision:contract-ordinance-named-leaves",
            "decision:contract-ordinance-named-fireworks",
        ],
    )
    .await;
    let title = |read: BTreeMap<String, String>| read.get("title").cloned();
    let read = |number: u64| {
        let handle = numbered(&o.collection, number);
        async move { title(store.fields(&handle).await.expect("a held number resolves")) }
    };
    assert_eq!(read(2).await.as_deref(), Some("Parking"));
    assert_eq!(
        read(3).await,
        title(
            store
                .fields(&o.leaves)
                .await
                .expect("the archived member reads")
        ),
        "an archived member's number still resolves to it"
    );
    let formers = store.former_handles().await.expect("the handles list");
    assert!(
        formers
            .iter()
            .any(|f| f.former == numbered(&o.collection, 2)),
        "a number a member holds is a handle it answers to: {formers:?}"
    );
    assert!(
        !formers
            .iter()
            .any(|f| f.former == numbered(&o.collection, 9)),
        "a number nobody holds is no handle"
    );
    let next = || async {
        crate::memory::testing::reads_of(store)
            .numbering_of(&o.collection)
            .await
            .expect("the collection reads")
            .expect("it numbers its members")
            .next_number
    };
    assert_eq!(
        next().await,
        5,
        "the largest held is 4, archived 3 included"
    );

    // A write the numbering refuses leaves the store as it was.
    let sign = EntityId("decision:contract-ordinance-guard-signs".into());
    add(
        store,
        NewEntity {
            parent: Some(o.collection.clone()),
            ..NewEntity::new(sign.clone(), "Sign height", "contract-fixture")
        },
    )
    .await;
    let number = |value: &str| {
        state(NewFact {
            fields: BTreeMap::from([("number".to_string(), value.to_string())]),
            ..NewFact::about(
                sign.clone(),
                format!("signs take {value}"),
                date(2026, 5, 3),
            )
        })
    };
    let refused = store.capture(number("4")).await;
    assert!(
        matches!(refused, Err(MemoryError::NumberTaken { .. })),
        "a held number is refused: {refused:?}"
    );
    assert_eq!(next().await, 5, "a refused capture wrote nothing");
    assert!(
        !store
            .fields(&sign)
            .await
            .expect("the member reads")
            .contains_key("number"),
        "the member holds no number"
    );
    let claim = store
        .capture(number("5"))
        .await
        .expect("capture ok")
        .written()
        .expect("the next free number lands");
    assert_eq!(next().await, 6, "the next number moved");
    let refused = store
        .update_fact(
            &claim.address(),
            state_patch(FactPatch {
                fields: BTreeMap::from([("number".to_string(), "1".to_string())]),
                ..FactPatch::default()
            }),
            &other_caller(),
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::NumberTaken { .. })),
        "an edit onto a held number is refused: {refused:?}"
    );
    assert_eq!(
        store
            .fields(&numbered(&o.collection, 5))
            .await
            .expect("5 names the sign")
            .get("number")
            .map(String::as_str),
        Some("5"),
        "a refused edit left the number"
    );
}

/// Every spec above, in one call — see [`base::run_all`].
pub async fn run_all_numbered(store: &LogMemory) {
    numbers_are_held_as_stored(store).await;
    super::typed_addresses::run_all_typed_addresses(store).await;
}
