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
    // A blank value of a key that is no number takes the key off.
    let set = |value: &str| {
        state_patch(FactPatch {
            fields: BTreeMap::from([("title".to_string(), value.to_string())]),
            ..FactPatch::default()
        })
    };
    let titled = store
        .capture(state(NewFact {
            fields: BTreeMap::from([("title".to_string(), "Signs".to_string())]),
            ..NewFact::about(sign.clone(), "signs are titled", date(2026, 5, 4))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("an ordinary key lands");
    store
        .update_fact(&titled.address(), set(""), &other_caller())
        .await
        .expect("a blank ordinary key lands");
    assert!(
        !store
            .fields(&sign)
            .await
            .expect("the member reads")
            .contains_key("title"),
        "an ordinary key set blank is taken off"
    );
}

/// **A refusal by the numbering writes nothing, whichever verb it refuses.** A
/// merge, a move under the collection and the declaration of a counter are each
/// refused for a number, and the store then holds the fields, the next number
/// and the declared types it held before. The refusals themselves are decided
/// where the rules live; this case proves the refused write left no trace.
pub async fn a_write_the_numbering_refuses_changes_nothing(store: &LogMemory) {
    use crate::memory::types::{DeclaredType, Field};
    let o = ordinances(
        store,
        "Town bylaws",
        [
            "topic:contract-bylaws-atomic",
            "decision:contract-bylaw-atomic-curfew",
            "decision:contract-bylaw-atomic-parking",
            "decision:contract-bylaw-atomic-leaves",
            "decision:contract-bylaw-atomic-fireworks",
        ],
    )
    .await;
    // Outside the collection, holding the 2 that parking holds inside it.
    let outsider = EntityId("decision:contract-bylaw-atomic-outsider".into());
    add(
        store,
        NewEntity::new(outsider.clone(), "Outside rule", "contract-fixture"),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: BTreeMap::from([("number".to_string(), "2".to_string())]),
            ..NewFact::about(outsider.clone(), "outside rule is 2", date(2026, 5, 3))
        }),
    )
    .await;
    // A member with no number: merging the outsider into it would give the
    // collection two holders of 2.
    let signs = EntityId("decision:contract-bylaw-atomic-signs".into());
    add(
        store,
        NewEntity {
            parent: Some(o.collection.clone()),
            ..NewEntity::new(signs.clone(), "Sign rule", "contract-fixture")
        },
    )
    .await;
    // Parking confirmed its 2 once more: as a counter it would hold 2 + 2, the
    // number fireworks holds.
    capture(
        store,
        state(NewFact {
            fields: BTreeMap::from([("number".to_string(), "2".to_string())]),
            ..NewFact::about(o.parking.clone(), "parking confirmed", date(2026, 5, 4))
        }),
    )
    .await;
    let held = || async {
        let mut fields = Vec::new();
        for handle in [&o.parking, &outsider, &signs] {
            fields.push(store.fields(handle).await.expect("fields read"));
        }
        let next = crate::memory::testing::reads_of(store)
            .numbering_of(&o.collection)
            .await
            .expect("the collection reads")
            .expect("it numbers its members")
            .next_number;
        let declared = store.declared_types().await.expect("the roster reads");
        (fields, next, declared.len())
    };
    let before = held().await;

    let merged = store
        .merge(
            &outsider,
            &signs,
            Some("one rule filed twice"),
            date(2026, 6, 2),
            &other_caller(),
            Some("session-atomic"),
        )
        .await;
    assert!(
        matches!(merged, Err(MemoryError::NumberTaken { .. })),
        "a merge that would give two members one number is refused: {merged:?}"
    );
    let moved = store
        .rename_entity(
            &outsider,
            &outsider,
            Some(o.collection.clone()),
            date(2026, 6, 2),
            crate::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(moved, Err(MemoryError::NumberTaken { .. })),
        "a move under the collection with a held number is refused: {moved:?}"
    );
    let counter = DeclaredType::new("contract-atomic-counter", vec![Field::summing("number")]);
    let declared = store.declare_type(counter, None).await;
    assert!(
        matches!(declared, Err(MemoryError::NumberTaken { .. })),
        "a counter that makes parking hold 4 is refused: {declared:?}"
    );
    assert_eq!(
        held().await,
        before,
        "the three refusals left the fields, the next number and the declared types as they were"
    );
}

/// Every spec above, in one call — see [`base::run_all`].
pub async fn run_all_numbered(store: &LogMemory) {
    numbers_are_held_as_stored(store).await;
    a_write_the_numbering_refuses_changes_nothing(store).await;
    super::typed_addresses::run_all_typed_addresses(store).await;
}
