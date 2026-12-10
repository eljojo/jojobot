//! **The State keeps the caller's type that a shipped declaration took the name from.**
//! Nothing but the two declaration events says it happened, so the State derives it.

use std::sync::{Arc, Mutex};

use super::tests::{moment, object, under};
use super::{ClaimEvent, State};
use crate::log::Event;
use crate::memory::types::{DeclaredType, Displaced, Field, Origin, ValueType};

fn keys(name: &str, origin: Origin, keys: &[&str]) -> DeclaredType {
    DeclaredType {
        origin,
        ..DeclaredType::new(
            name,
            keys.iter()
                .map(|key| Field::new(key, ValueType::Text))
                .collect(),
        )
    }
}

fn declared(
    declaration: DeclaredType,
    at: Option<&str>,
    source_time: Option<&str>,
) -> Event<ClaimEvent> {
    Event {
        written_at: at.map(moment),
        imported_source_time: source_time.map(moment),
        ..under(
            None,
            None,
            ClaimEvent::TypeDeclared {
                kind: object(&declaration.name),
                declaration,
            },
        )
    }
}

fn state_of(events: impl IntoIterator<Item = Event<ClaimEvent>>) -> State {
    let mut state = State::default();
    for event in events {
        state.apply(&event);
    }
    state
}

fn day(text: &str) -> jiff::civil::Date {
    text.parse().expect("a day")
}

#[test]
fn a_shipped_declaration_over_a_callers_keeps_the_callers_type_and_the_landing_day() {
    let theirs = keys("sloth", Origin::Declared, &["mood", "hat"]);
    let state = state_of([
        declared(theirs.clone(), Some("2026-05-01T10:00:00Z"), None),
        declared(
            keys("sloth", Origin::Shipped, &["mood"]),
            Some("2026-06-02T23:30:00Z"),
            None,
        ),
    ]);
    assert_eq!(
        state.displaced_type("sloth"),
        Some(Displaced {
            name: "sloth".into(),
            fields: theirs.fields,
            replaced_on: day("2026-06-02"),
        })
    );
}

#[test]
fn the_landing_day_is_the_source_time_of_an_import_before_the_write_time() {
    let state = state_of([
        declared(keys("sloth", Origin::Declared, &["hat"]), None, None),
        declared(
            keys("sloth", Origin::Shipped, &["mood"]),
            Some("2026-06-02T00:00:00Z"),
            Some("2026-03-04T12:00:00Z"),
        ),
    ]);
    assert_eq!(
        state.displaced_type("sloth").map(|held| held.replaced_on),
        Some(day("2026-03-04"))
    );
}

#[test]
fn a_landing_event_with_no_time_keeps_no_displacement() {
    let state = state_of([
        declared(keys("sloth", Origin::Declared, &["hat"]), None, None),
        declared(keys("sloth", Origin::Shipped, &["mood"]), None, None),
    ]);
    assert_eq!(state.displaced_type("sloth"), None);
    assert_eq!(
        state.declared(&object("sloth")).map(|held| held.origin),
        Some(Origin::Shipped),
        "the shipped declaration still lands"
    );
}

#[test]
fn only_a_shipped_declaration_over_a_callers_displaces() {
    let at = Some("2026-06-02T00:00:00Z");
    for (label, events) in [
        (
            "shipped over nothing",
            vec![declared(
                keys("sloth", Origin::Shipped, &["mood"]),
                at,
                None,
            )],
        ),
        (
            "shipped over shipped",
            vec![
                declared(keys("sloth", Origin::Shipped, &["mood"]), at, None),
                declared(keys("sloth", Origin::Shipped, &["mood", "hat"]), at, None),
            ],
        ),
        (
            "declared over declared",
            vec![
                declared(keys("sloth", Origin::Declared, &["mood"]), at, None),
                declared(keys("sloth", Origin::Declared, &["mood", "hat"]), at, None),
            ],
        ),
    ] {
        assert_eq!(
            state_of(events).displaced_type("sloth"),
            None,
            "{label} displaces nothing"
        );
    }
}

#[test]
fn a_withdrawal_drops_the_note_with_the_declaration() {
    let mut state = state_of([
        declared(
            keys("sloth", Origin::Declared, &["hat"]),
            Some("2026-05-01T00:00:00Z"),
            None,
        ),
        declared(
            keys("sloth", Origin::Shipped, &["mood"]),
            Some("2026-06-02T00:00:00Z"),
            None,
        ),
    ]);
    assert!(state.displaced_type("sloth").is_some());
    state.apply(&under(
        None,
        None,
        ClaimEvent::TypeWithdrawn {
            kind: object("sloth"),
        },
    ));
    assert_eq!(state.displaced_type("sloth"), None);
}

#[test]
fn a_snapshot_round_trip_keeps_the_note() {
    let state = state_of([
        declared(
            keys("sloth", Origin::Declared, &["hat"]),
            Some("2026-05-01T00:00:00Z"),
            None,
        ),
        declared(
            keys("sloth", Origin::Shipped, &["mood"]),
            Some("2026-06-02T00:00:00Z"),
            None,
        ),
    ]);
    let bytes = serde_json::to_vec(&state).expect("the State serializes");
    let back: State = serde_json::from_slice::<State>(&bytes)
        .expect("the State reads back")
        .restored()
        .expect("it restores");
    assert_eq!(back.displaced_type("sloth"), state.displaced_type("sloth"));
}

#[test]
fn a_snapshot_written_before_the_note_existed_reads_back_with_none() {
    let state = state_of([declared(
        keys("sloth", Origin::Shipped, &["mood"]),
        Some("2026-06-02T00:00:00Z"),
        None,
    )]);
    let mut value = serde_json::to_value(&state).expect("the State serializes");
    value
        .as_object_mut()
        .expect("a map")
        .remove("displaced")
        .expect("the State serializes the note");
    let back: State = serde_json::from_value(value).expect("an older snapshot reads back");
    assert_eq!(back.displaced_type("sloth"), None);
}

#[tokio::test]
async fn the_reads_handle_serves_the_note() {
    let held = Arc::new(Mutex::new(state_of([
        declared(
            keys("sloth", Origin::Declared, &["hat"]),
            Some("2026-05-01T00:00:00Z"),
            None,
        ),
        declared(
            keys("sloth", Origin::Shipped, &["mood"]),
            Some("2026-06-02T00:00:00Z"),
            None,
        ),
    ])));
    let reads = super::Reads::new(held, Arc::new(|| Ok(())));
    let served = reads
        .displaced_type("sloth")
        .await
        .expect("the handle reads")
        .expect("the type was displaced");
    assert_eq!(served.replaced_on, day("2026-06-02"));
    assert_eq!(
        reads.displaced_type("walrus").await.expect("reads"),
        None,
        "a name nothing displaced answers none"
    );
}

#[test]
fn the_reconcile_stamps_each_declaration_with_the_boots_moment() {
    let at = moment("2026-06-02T08:00:00Z");
    let held = state_of([declared(
        keys("sloth", Origin::Declared, &["hat"]),
        Some("2026-05-01T00:00:00Z"),
        None,
    )]);
    let events = super::import::reconcile_shipped_declarations(
        &held,
        &[keys("sloth", Origin::Shipped, &["mood"])],
        at,
    );
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].written_at, Some(at));
    let after = state_of([
        declared(
            keys("sloth", Origin::Declared, &["hat"]),
            Some("2026-05-01T00:00:00Z"),
            None,
        ),
        events[0].clone(),
    ]);
    assert_eq!(
        after.displaced_type("sloth").map(|held| held.replaced_on),
        Some(day("2026-06-02")),
        "a boot that ships over a caller's type leaves the day it did so"
    );
}

/// **The refusal of a redeclaration carries the record the read serves, and a later
/// shipped declaration leaves it.** The later one is the same again or a changed one.
/// Sabotage: a shipped declaration over a shipped one records what it replaced.
#[tokio::test]
async fn a_later_shipped_declaration_leaves_the_record_the_first_one_kept() {
    use crate::memory::MemoryError;

    let (writes, reads, _) = crate::memory::testing::state_log::state_log();
    let theirs = keys("sloth", Origin::Declared, &["mood", "hat"]);
    let shipped = keys("sloth", Origin::Shipped, &["mood"]);
    writes.declare_type(theirs.clone(), None).await.unwrap();
    writes.declare_type(shipped.clone(), None).await.unwrap();

    let served = reads.declared_types().await.unwrap();
    assert_eq!(
        served.iter().find(|held| held.name == "sloth"),
        Some(&shipped)
    );
    let kept = reads
        .displaced_type("sloth")
        .await
        .unwrap()
        .expect("the type was displaced");
    assert_eq!(kept.fields, theirs.fields);

    for later in [shipped, keys("sloth", Origin::Shipped, &["tail"])] {
        writes.declare_type(later, None).await.unwrap();
        let refused = writes.declare_type(theirs.clone(), None).await;
        assert!(
            matches!(
                &refused,
                Err(MemoryError::ShippedType { displaced: Some(told), .. }) if *told == kept
            ),
            "{refused:?}"
        );
    }
    let served = reads.declared_types().await.unwrap();
    assert_eq!(
        served.iter().find(|held| held.name == "sloth"),
        Some(&keys("sloth", Origin::Shipped, &["tail"])),
        "a refusal that carries the displaced record leaves the served type"
    );
}
