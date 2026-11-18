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

/// A role merged into another thing, as the log records it.
fn merged_into_a_survivor(state: &mut State) {
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("k2"),
            body: body("person", "homer"),
        },
        ClaimEvent::AddressBound {
            object: object("k2"),
            address: "person:homer".to_string(),
        },
        ClaimEvent::ObjectsMerged {
            folded: object("k1"),
            survivor: object("k2"),
            records: vec![super::MovedRecord {
                record: record("k1/f1"),
                label: "f1".into(),
            }],
            writes: vec![super::MovedWrite {
                record: record("k1/f1"),
                key: key(ROLE_CLAIMED_AT),
                from_ordinal: 1,
                ordinal: 1,
            }],
        },
    ] {
        state.apply(&under(None, None, event));
    }
}

/// **A role renewed and then merged into another thing keeps its renewal.** The
/// renewal was kept under the role's own object, and the survivor serves the role's
/// writes, so a read of the survivor takes the renewal and not the claim's moment.
#[test]
fn a_renewed_role_merged_into_another_thing_keeps_its_renewal() {
    let mut state = a_claimed_role();
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED)));
    merged_into_a_survivor(&mut state);

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k2"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(RENEWED),
        "the survivor serves the renewed moment"
    );
}

/// **A write of the moment on the survivor supersedes the renewal the folded role
/// kept**, as a write on the role itself does.
#[test]
fn a_write_of_the_moment_on_the_survivor_drops_the_folded_roles_renewal() {
    let mut state = a_claimed_role();
    state.note_lease("role:alpha", RENEWED, at(RENEWED));
    merged_into_a_survivor(&mut state);

    state.apply(&under(
        None,
        None,
        ClaimEvent::FieldWritten {
            record: record("k1/f1"),
            subject: object("k2"),
            key: key(ROLE_CLAIMED_AT),
            ordinal: 2,
            class: WriteClass::Sets,
            write: FieldValue::Set("1970-01-01T00:00:00Z".to_string()),
            targets: Vec::new(),
        },
    ));

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k2"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some("1970-01-01T00:00:00Z")
    );
}

/// **A renewal older than the survivor's own claim is not served.** Role `alpha` was
/// renewed, role `beta` was claimed after that, and `alpha` was merged into `beta`:
/// the newest write of the moment is `beta`'s claim, as it was before renewals left
/// the log, and the older renewal must not hide it.
#[test]
fn a_renewal_older_than_the_survivors_claim_is_not_served() {
    const LATER: &str = "2026-05-28T20:57:40Z";
    let mut state = a_claimed_role();
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED)));
    let stamped = |when: &str, event: ClaimEvent| {
        let mut event = under(None, None, event);
        event.written_at = Some(at(when));
        event
    };
    for event in [
        under(
            None,
            None,
            ClaimEvent::ObjectCreated {
                object: object("k2"),
                body: body("role", "beta"),
            },
        ),
        under(
            None,
            None,
            ClaimEvent::AddressBound {
                object: object("k2"),
                address: "role:beta".to_string(),
            },
        ),
        under(
            None,
            None,
            ClaimEvent::RecordCreated {
                record: record("k2/f1"),
                claim: claim("f1", "k2", "beta claims the role", 1),
            },
        ),
        stamped(
            LATER,
            ClaimEvent::FieldWritten {
                record: record("k2/f1"),
                subject: object("k2"),
                key: key(ROLE_CLAIMED_AT),
                ordinal: 1,
                class: WriteClass::Sets,
                write: FieldValue::Set(LATER.to_string()),
                targets: Vec::new(),
            },
        ),
        under(
            None,
            None,
            ClaimEvent::ObjectsMerged {
                folded: object("k1"),
                survivor: object("k2"),
                records: vec![super::MovedRecord {
                    record: record("k1/f1"),
                    label: "f2".into(),
                }],
                writes: vec![super::MovedWrite {
                    record: record("k1/f1"),
                    key: key(ROLE_CLAIMED_AT),
                    from_ordinal: 1,
                    // The folded role's claim is the older write, so a merge places
                    // it before the survivor's, as it orders writes by their stamps.
                    ordinal: 0,
                }],
            },
        ),
    ] {
        state.apply(&event);
    }

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k2"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(LATER),
        "the survivor's claim is the newest write of the moment"
    );
}

/// **Two renewals kept at the same moment: the survivor's own is served.** The
/// store and the fake keep the survivor's row on a tie, so the State does too, and
/// not whichever of the two comes last in the order its objects are held.
#[test]
fn a_tie_between_two_renewals_goes_to_the_survivor() {
    const OTHER: &str = "2026-05-28T20:40:00Z";
    let mut state = a_claimed_role();
    for event in [
        ClaimEvent::ObjectCreated {
            object: object("k3"),
            body: body("role", "gamma"),
        },
        ClaimEvent::AddressBound {
            object: object("k3"),
            address: "role:gamma".to_string(),
        },
        ClaimEvent::RecordCreated {
            record: record("k3/f1"),
            claim: claim("f1", "k3", "gamma claims the role", 1),
        },
        ClaimEvent::FieldWritten {
            record: record("k3/f1"),
            subject: object("k3"),
            key: key(ROLE_CLAIMED_AT),
            ordinal: 1,
            class: WriteClass::Sets,
            write: FieldValue::Set(CLAIMED.to_string()),
            targets: Vec::new(),
        },
    ] {
        state.apply(&under(None, None, event));
    }
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED)));
    assert!(state.note_lease("role:gamma", OTHER, at(RENEWED)));
    state.apply(&under(
        None,
        None,
        ClaimEvent::ObjectsMerged {
            folded: object("k3"),
            survivor: object("k1"),
            records: vec![super::MovedRecord {
                record: record("k3/f1"),
                label: "f2".into(),
            }],
            writes: vec![super::MovedWrite {
                record: record("k3/f1"),
                key: key(ROLE_CLAIMED_AT),
                from_ordinal: 1,
                ordinal: 0,
            }],
        },
    ));

    assert_eq!(
        claimed_at(&state).as_deref(),
        Some(RENEWED),
        "the survivor's renewal is the one a tie keeps"
    );
}
