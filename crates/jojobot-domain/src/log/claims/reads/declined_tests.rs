use super::super::tests::{body, object, stamped};
use super::super::{ClaimEvent, ObjectBody, State};
use crate::memory::EntityId;

fn state_of(things: &[(&str, &str)], merges: &[(&str, &str)]) -> State {
    crate::memory::kinds::load_shipped();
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
    assert!(state.reads_from_the_store(&object("person:homer")));
    assert!(state.reads_from_the_store(&object("person:apu")));
    assert!(!state.reads_from_the_store(&object("person:marge")));
}

/// **A role merged twice into one thing declines that survivor**: a thing a role was
/// folded into holds the lease the role held, so the store reads it until the
/// heartbeat is read from the State. The roles are folded away and decline nothing.
#[test]
fn a_role_merged_twice_declines_the_survivor() {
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
    assert_eq!(state.declined_among(None), ids(&["person:homer"]));
}

/// **A role folded into a role declines the surviving role**, by either rule: it
/// holds a lease and a merge touched it. A role no merge touched is declined for its
/// lease alone, and a thing no merge touched is not declined.
#[test]
fn a_role_merged_into_a_role_declines_the_survivor() {
    let state = state_of(
        &[
            ("role", "role:gamma"),
            ("role", "role:delta"),
            ("role", "role:epsilon"),
            ("person", "person:homer"),
        ],
        &[("role:gamma", "role:delta")],
    );
    assert_eq!(
        state.declined_among(None),
        ids(&["role:delta", "role:epsilon"])
    );
}
