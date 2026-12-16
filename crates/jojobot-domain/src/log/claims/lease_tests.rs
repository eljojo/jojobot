//! **A role's renewal is served from the overlay and recorded in no event.** The
//! claim's own write stays as the log holds it; a read takes the renewal's moment
//! until a claim or a release writes `claimed_at` again.

use super::tests::{body, claim, key, object, record, under};
use super::{ClaimEvent, FieldValue, State};
use crate::memory::filter::{Filter, Test};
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
fn a_renewals_signal_marks_the_newest_change() {
    let state = a_claimed_role();
    let kept_at = at(RENEWED);
    let changed_at = kept_at + jiff::SignedDuration::from_millis(2);
    assert!(state.note_lease("role:alpha", RENEWED, kept_at, Some(changed_at)));
    let ages = state.field_ages_of(&object("k1"), &state.declared_types());
    assert_eq!(ages.keys[ROLE_CLAIMED_AT], kept_at);
    assert_eq!(ages.newest, Some(changed_at));
    state.load_leases([("k1", RENEWED, kept_at, Some(changed_at))]);
    assert_eq!(state.newest_change(&object("k1")), Some(changed_at));
}

/// **A row filed under an object id that is not the object's handle loads and is served.**
/// A role born on the log has no entity row, so the home files its renewal under the
/// object's own id and no handle names the row. A row under a key no object answers to is
/// skipped.
#[test]
fn a_row_filed_under_an_object_id_loads_and_is_served() {
    let state = a_claimed_role();
    assert_eq!(claimed_at(&state).as_deref(), Some(CLAIMED));
    let kept_at = at(RENEWED);
    state.load_leases([
        ("k1", RENEWED, kept_at, Some(kept_at)),
        ("nothing-answers-to-this", CLAIMED, kept_at, Some(kept_at)),
    ]);
    assert_eq!(claimed_at(&state).as_deref(), Some(RENEWED));

    state.load_leases([("role:alpha", RENEWED, kept_at, Some(kept_at))]);
    assert_eq!(
        claimed_at(&state).as_deref(),
        Some(RENEWED),
        "a key that is a spelling of the object still loads"
    );
}

#[tokio::test]
async fn a_renewal_is_served_through_the_reads_handle() {
    use std::sync::{Arc, Mutex};

    let held = Arc::new(Mutex::new(a_claimed_role()));
    let reads = super::Reads::new(held.clone(), Arc::new(|| Ok(())));
    let role = EntityId("role:alpha".into());
    assert_eq!(
        reads.fields(&role).await.expect("the role reads")[ROLE_CLAIMED_AT],
        CLAIMED
    );
    assert!(
        held.lock()
            .expect("the State")
            .note_lease("role:alpha", RENEWED, at(RENEWED), None)
    );
    assert_eq!(
        reads.fields(&role).await.expect("the renewed role reads")[ROLE_CLAIMED_AT],
        RENEWED
    );
    assert_eq!(
        reads.image_field(&role, ROLE_CLAIMED_AT),
        Some(Some(RENEWED.into()))
    );
    assert!(
        reads
            .scan_entity(&role)
            .await
            .expect("the role document reads")
            .is_some()
    );
    assert_eq!(reads.scan().await.expect("the corpus reads").len(), 1);
    assert!(
        !reads
            .has_prose(&role)
            .await
            .expect("the role's prose reads")
    );
}

#[test]
fn a_renewal_is_what_every_read_of_the_lease_serves() {
    let state = a_claimed_role();
    assert_eq!(claimed_at(&state).as_deref(), Some(CLAIMED));

    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED), None));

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
    let holding = |value: &str| {
        let held = state.keys_holding(ROLE_CLAIMED_AT, &Test::Equals(value.to_string()), None);
        let tree = Filter::equals(ROLE_CLAIMED_AT, value);
        assert_eq!(state.kept_by(&tree, None), (held.clone(), true));
        held
    };
    assert_eq!(holding(RENEWED), vec![EntityId("role:alpha".to_string())]);
    assert!(
        holding(CLAIMED).is_empty(),
        "the claim's moment is no longer held"
    );
}

#[test]
fn a_write_of_the_moment_drops_the_renewal() {
    let mut state = a_claimed_role();
    state.note_lease("role:alpha", RENEWED, at(RENEWED), None);

    // A release writes an older moment; the renewal must not hide it.
    state.apply(&under(None, None, write(2, "1970-01-01T00:00:00Z")));

    assert_eq!(claimed_at(&state).as_deref(), Some("1970-01-01T00:00:00Z"));
}

#[test]
fn the_renewal_is_no_part_of_the_state() {
    let kept = a_claimed_role();
    let renewed = a_claimed_role();
    renewed.note_lease("role:alpha", RENEWED, at(RENEWED), None);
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
    state.note_lease("role:alpha", RENEWED, at(RENEWED), None);
    state.load_leases([("k2", RENEWED, at(RENEWED), None)]);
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

/// **A role renewed and then merged into another thing does not carry its renewal.**
/// A merge keeps the survivor's own renewal and drops the folded role's, and nothing
/// is compared between them: the survivor serves the moment of the claim it inherited.
#[test]
fn a_renewed_role_merged_into_another_thing_does_not_carry_its_renewal() {
    let mut state = a_claimed_role();
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED), None));
    merged_into_a_survivor(&mut state);

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k2"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(CLAIMED),
        "the survivor serves the claim's moment, not the folded role's renewal"
    );
}

/// **A row filed under the handle of a merged-away role loads onto nobody.** A merge whose
/// clear of the home was lost leaves the row there, and the handle still names the folded
/// role; following it to the survivor would serve the survivor as renewed at the folded
/// role's moment.
#[test]
fn a_row_filed_under_the_handle_of_a_merged_away_role_is_skipped() {
    let mut state = a_claimed_role();
    merged_into_a_survivor(&mut state);
    state.load_leases([("role:alpha", RENEWED, at(RENEWED), None)]);

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k2"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(CLAIMED),
        "the survivor serves the claim's moment, not a renewal filed under the folded handle"
    );
}

/// **Role `beta` is claimed at `claimed_at` and merged into role `alpha`**, so `alpha`
/// inherits that claim and the write of the moment it carries.
fn beta_claimed_at_and_merged_into_alpha(state: &mut State, claimed_at: &str) {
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
            claimed_at,
            ClaimEvent::FieldWritten {
                record: record("k2/f1"),
                subject: object("k2"),
                key: key(ROLE_CLAIMED_AT),
                ordinal: 1,
                class: WriteClass::Sets,
                write: FieldValue::Set(claimed_at.to_string()),
                targets: Vec::new(),
            },
        ),
        under(
            None,
            None,
            ClaimEvent::ObjectsMerged {
                folded: object("k2"),
                survivor: object("k1"),
                records: vec![super::MovedRecord {
                    record: record("k2/f1"),
                    label: "f2".into(),
                }],
                writes: vec![super::MovedWrite {
                    record: record("k2/f1"),
                    key: key(ROLE_CLAIMED_AT),
                    from_ordinal: 1,
                    ordinal: 2,
                }],
            },
        ),
    ] {
        state.apply(&event);
    }
}

/// **A renewal older than a claim the survivor inherited is not served.** Role `alpha`
/// was renewed, role `beta` was claimed after that, and `beta` was merged into
/// `alpha`: the newest write of the moment is the claim `alpha` inherited, as it was
/// before renewals left the log, and the older renewal must not hide it.
#[test]
fn a_renewal_older_than_an_inherited_claim_is_not_served() {
    const LATER: &str = "2026-05-28T20:57:40Z";
    let mut state = a_claimed_role();
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED), None));
    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(RENEWED),
        "the renewal is served until a newer write is held"
    );
    beta_claimed_at_and_merged_into_alpha(&mut state, LATER);

    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(LATER),
        "the inherited claim is the newest write of the moment"
    );
}

/// **A renewal newer than a claim the survivor inherited is served.** Role `alpha` was
/// claimed, role `beta` was claimed and merged into `alpha`, and `alpha`'s renewal was
/// made after that claim: the renewal is the newest write of the moment and the
/// inherited claim must not hide it. The pair of
/// [`a_renewal_older_than_an_inherited_claim_is_not_served`].
#[test]
fn a_renewal_newer_than_an_inherited_claim_is_served() {
    const EARLIER: &str = "2026-05-28T20:29:40Z";
    let mut state = a_claimed_role();
    beta_claimed_at_and_merged_into_alpha(&mut state, EARLIER);
    let declared = state.declared_types_shared();
    assert_eq!(
        state
            .fields(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(EARLIER),
        "the inherited claim is the newest write of the moment until a renewal is held"
    );
    assert!(state.note_lease("role:alpha", RENEWED, at(RENEWED), None));
    assert_eq!(
        state
            .fields(&object("k1"), &declared)
            .get(ROLE_CLAIMED_AT)
            .map(String::as_str),
        Some(RENEWED),
        "the renewal made after the inherited claim is the newest write of the moment"
    );
}
