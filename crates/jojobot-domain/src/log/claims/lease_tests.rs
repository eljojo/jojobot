//! **A role's renewal is served from the overlay and recorded in no event.** The
//! claim's own write stays as the log holds it; a read takes the renewal's moment
//! until a claim or a release writes `claimed_at` again.

use super::tests::{body, claim, key, object, record, under};
use super::{ClaimEvent, FieldValue, State};
use crate::memory::filter::Test;
use crate::memory::{EntityId, WriteClass};
use crate::session::ROLE_CLAIMED_AT;

const CLAIMED: &str = "2026-05-28T20:27:40Z";
const RENEWED: &str = "2026-05-28T20:32:40Z";

fn at(text: &str) -> jiff::Timestamp {
    text.parse().expect("a timestamp")
}

fn write(ordinal: u64, value: &str) -> ClaimEvent {
    ClaimEvent::FieldWritten {
        record: record("k1/f1"),
        subject: object("k1"),
        key: key(ROLE_CLAIMED_AT),
        ordinal,
        class: WriteClass::Sets,
        write: FieldValue::Set(value.to_string()),
        targets: Vec::new(),
    }
}

/// A role object holding a claim, as a claim lands it.
fn a_claimed_role() -> State {
    crate::memory::kinds::load_shipped();
    let mut state = State::default();
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("k1"),
            body: body("role", "alpha"),
        },
        ClaimEvent::AddressBound {
            object: object("k1"),
            address: "role:alpha".to_string(),
        },
        ClaimEvent::RecordCreated {
            record: record("k1/f1"),
            claim: claim("f1", "k1", "alpha claims the role", 1),
        },
        write(1, CLAIMED),
    ] {
        state.apply(&under(None, None, event));
    }
    state
}

fn claimed_at(state: &State) -> Option<String> {
    let declared = state.declared_types_shared();
    state
        .fields(&object("k1"), &declared)
        .remove(ROLE_CLAIMED_AT)
}

#[test]
fn a_renewal_is_what_every_read_of_the_lease_serves() {
    let state = a_claimed_role();
    assert_eq!(claimed_at(&state).as_deref(), Some(CLAIMED));

    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED)));

    let declared = state.declared_types_shared();
    assert_eq!(claimed_at(&state).as_deref(), Some(RENEWED), "fields");
    assert_eq!(
        state
            .fields_served(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(RENEWED),
        "fields_served"
    );
    assert_eq!(
        state
            .held_since(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT),
        Some(&at(RENEWED)),
        "the age is the renewal's"
    );
    let holding =
        |value: &str| state.keys_holding(ROLE_CLAIMED_AT, &Test::Equals(value.to_string()), None);
    assert_eq!(holding(RENEWED), vec![EntityId("role:alpha".to_string())]);
    assert!(
        holding(CLAIMED).is_empty(),
        "the claim's moment is no longer held"
    );
}

#[test]
fn a_write_of_the_moment_drops_the_renewal() {
    let mut state = a_claimed_role();
    state.note_lease("role:alpha", RENEWED, at(RENEWED));

    // A release writes an older moment; the renewal must not hide it.
    state.apply(&under(None, None, write(2, "1970-01-01T00:00:00Z")));

    assert_eq!(claimed_at(&state).as_deref(), Some("1970-01-01T00:00:00Z"));
}

#[test]
fn the_renewal_is_no_part_of_the_state() {
    let kept = a_claimed_role();
    let renewed = a_claimed_role();
    renewed.note_lease("role:alpha", RENEWED, at(RENEWED));
    assert_eq!(kept, renewed, "equal States differ only by the overlay");
    assert_eq!(
        serde_json::to_string(&kept).expect("serializes"),
        serde_json::to_string(&renewed).expect("serializes"),
        "a snapshot holds no renewal"
    );
    assert_eq!(
        claimed_at(&renewed.clone()).as_deref(),
        Some(RENEWED),
        "a clone keeps what it was lent"
    );
}

#[test]
fn a_load_replaces_what_was_held_and_skips_a_role_that_is_not_there() {
    let state = a_claimed_role();
    state.note_lease("role:alpha", RENEWED, at(RENEWED));
    state.load_leases([("role:beta", RENEWED, at(RENEWED))]);
    assert_eq!(claimed_at(&state).as_deref(), Some(CLAIMED));
}
