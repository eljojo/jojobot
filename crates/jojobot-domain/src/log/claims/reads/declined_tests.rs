use super::super::tests::{body, object, stamped};
use super::super::{ClaimEvent, ObjectBody, State};
use crate::memory::EntityId;

fn state_of(things: &[(&str, &str)], merges: &[(&str, &str)]) -> State {
    let mut state = State::default();
    let mut events = Vec::new();
    for (kind, name) in things {
        events.push(ClaimEvent::ObjectCreated {
            object: object(name),
            body: ObjectBody { ..body(kind, name) },
        });
        events.push(ClaimEvent::AddressBound {
            object: object(name),
            address: (*name).to_string(),
        });
    }
    for (folded, survivor) in merges {
        events.push(ClaimEvent::ObjectsMerged {
            folded: object(folded),
            survivor: object(survivor),
            records: Vec::new(),
            writes: Vec::new(),
        });
    }
    for event in events {
        state.apply(&stamped(None, None, event));
    }
    state
}

fn ids(names: &[&str]) -> Vec<EntityId> {
    names.iter().map(|name| EntityId((*name).into())).collect()
}

/// **A chain of merges declines nothing**: A
/// folded into B and B into C, so only C is offered, and the State holds the version a merge gave it, so
/// the merge no longer sends a read to the store.
#[test]
fn a_chain_of_merges_declines_nothing() {
    let state = state_of(
        &[
            ("work", "work:alpha"),
            ("work", "work:beta"),
            ("work", "work:delta"),
        ],
        &[("work:alpha", "work:beta"), ("work:beta", "work:delta")],
    );
    assert_eq!(state.declined_among(None), ids(&[]));
}

/// **A merge that closes a loop declines everything under the end of its chain**: a
/// store whose merge rows loop is damage a person repairs, and only the store
/// answers a read of it as that. A thing no loop touches is not declined.
#[test]
fn a_merge_loop_sends_the_reads_it_touches_to_the_store() {
    let state = state_of(
        &[
            ("person", "person:homer"),
            ("person", "person:apu"),
            ("person", "person:marge"),
        ],
        &[
            ("person:apu", "person:homer"),
            ("person:homer", "person:apu"),
        ],
    );
    assert!(state.readable(&object("person:homer")).is_err());
    assert!(state.readable(&object("person:apu")).is_err());
    assert!(state.readable(&object("person:marge")).is_ok());
}

/// **A role merged twice into one thing declines nothing**: the lease the role held is
/// the State's own overlay, and the survivor's version carries what the roles' versions
/// held, so the State serves the survivor.
#[test]
fn a_role_merged_twice_is_served_by_the_state() {
    let state = state_of(
        &[
            ("role", "role:gamma"),
            ("role", "role:delta"),
            ("person", "person:homer"),
            ("person", "person:marge"),
        ],
        &[
            ("role:gamma", "person:homer"),
            ("role:delta", "person:homer"),
        ],
    );
    assert_eq!(state.declined_among(None), ids(&[]));
}

/// **A role folded into a role declines nothing either**: the surviving role's lease is
/// served from the State, as every other thing's is.
#[test]
fn a_role_merged_into_a_role_is_served_by_the_state() {
    let state = state_of(
        &[
            ("role", "role:gamma"),
            ("role", "role:delta"),
            ("role", "role:epsilon"),
            ("person", "person:homer"),
        ],
        &[("role:gamma", "role:delta")],
    );
    assert_eq!(state.declined_among(None), ids(&[]));
}

#[test]
fn one_position_card_miss_preserves_stored_damage() {
    let mut state = state_of(
        &[("work", "work:alpha"), ("work", "work:beta")],
        &[("work:alpha", "work:beta"), ("work:beta", "work:alpha")],
    );
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let error = state.recall_miss(&EntityId("work:q-2742".into()));
    assert!(
        matches!(&error, crate::memory::MemoryError::StoredDamage { things, .. }
        if !things.is_empty()),
        "{error:?}"
    );
}

/// **A view whose read meets stored damage is never answered as no view**, and a
/// name no view holds still is.
#[test]
fn a_damaged_view_is_damage_and_a_missing_view_is_no_view() {
    use crate::memory::MemoryError;

    let mut state = state_of(
        &[("view", "view:alpha"), ("view", "view:beta")],
        &[("view:alpha", "view:beta"), ("view:beta", "view:alpha")],
    );
    for event in
        crate::log::claims::import::reconcile_kinds(&state, &crate::memory::kinds::SHIPPED, &[])
    {
        state.apply(&event);
    }
    let now = crate::log::claims::moment::Moment::of_state(state);
    let damaged = now.view_named("alpha").err();
    assert!(
        matches!(&damaged, Some(MemoryError::StoredDamage { things, .. }) if !things.is_empty()),
        "{damaged:?}"
    );
    let missing = now.view_named("omega").err();
    assert!(
        matches!(&missing, Some(MemoryError::Declined(refused)) if refused.code == "NoSuchView"),
        "{missing:?}"
    );
}
