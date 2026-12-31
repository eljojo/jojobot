use super::super::tests::{body, claim, created, object, stamped, write};
use super::super::{ClaimEvent, ObjectBody, State};
use crate::memory::{EntityId, MemoryError};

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

/// **A chain of merges is no loop**: A folded into B and B into C, so C stands for all three.
#[test]
fn a_chain_of_merges_is_no_loop() {
    let state = state_of(
        &[
            ("work", "work:alpha"),
            ("work", "work:beta"),
            ("work", "work:delta"),
        ],
        &[("work:alpha", "work:beta"), ("work:beta", "work:delta")],
    );
    assert_eq!(state.merge_loops(), Vec::<String>::new());
    let end = state.known(&EntityId("work:alpha".into())).ok();
    assert_eq!(end, Some(&object("work:delta")));
}

/// **A thing whose merges lead back to it stands for itself**: it reads with a line that says so
/// and takes no write, and neither of the two reads as the other. A thing no loop touches does
/// not say it and takes a write.
#[test]
fn a_thing_in_a_loop_of_merges_reads_as_itself_and_takes_no_write() {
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
    let says = |name: &str| state.served_value(&object(name), "merge_loop");
    for name in ["person:homer", "person:apu"] {
        let known = state.known(&EntityId(name.into())).ok();
        assert_eq!(known, Some(&object(name)));
        let row = state.entity(&EntityId(name.into())).expect("it is listed");
        assert_eq!((row.merged_into, row.folded_names.len()), (None, 0));
        let said = says(name).expect("it says so");
        assert!(said.contains("person:homer") && said.contains("person:apu"));
        let refused = state.writable(&object(name));
        assert!(matches!(refused, Err(MemoryError::StoredDamage { .. })));
    }
    let mut looped = state.merge_loops();
    looped.sort();
    assert_eq!(looped, ["person:apu", "person:homer"]);
    assert_eq!(says("person:marge"), None);
    assert!(state.writable(&object("person:marge")).is_ok());
}

/// **A thing folded into one of a loop reads as that one**, and a later merge of a thing in a loop
/// moves nothing.
#[test]
fn a_loop_keeps_what_was_folded_into_it_and_takes_no_later_merge() {
    let (homer, apu, marge) = ("person:homer", "person:apu", "person:marge");
    let state = state_of(
        &[
            ("person", homer),
            ("person", apu),
            ("person", marge),
            ("work", "work:alpha"),
        ],
        &[
            ("work:alpha", apu),
            (apu, homer),
            (homer, apu),
            (homer, marge),
        ],
    );
    let known = |name: &str| state.known(&EntityId(name.into())).ok();
    let into = [("work:alpha", apu), (homer, homer), (marge, marge)];
    for (name, stands_for) in into {
        assert_eq!(known(name), Some(&object(stands_for)), "{name}");
    }
    let (apu, homer, alpha) = (object(apu), object(homer), object("work:alpha"));
    assert_eq!(state.folded_into(&apu).collect::<Vec<_>>(), [&alpha]);
    assert_eq!(state.folded_into(&homer).count(), 0);
    assert!(state.writable(&alpha).is_err() && state.writable(&homer).is_err());
    assert!(state.writable(&object(marge)).is_ok());
}

/// **A thing filed under one of a loop is under that one alone.** The first merge filed it under the
/// survivor, and a right that reaches what is under the survivor must not keep it.
#[test]
fn a_child_of_a_thing_in_a_loop_is_under_its_own_parent_alone() {
    let (apu, homer, alpha) = ("person:apu", "person:homer", "work:alpha");
    let mut state = state_of(&[("person", apu), ("person", homer)], &[]);
    let filed = ObjectBody {
        parent: Some(object(apu)),
        ..body("work", alpha)
    };
    let merge = |folded, survivor| ClaimEvent::ObjectsMerged {
        folded: object(folded),
        survivor: object(survivor),
        records: Vec::new(),
        writes: Vec::new(),
    };
    for event in [
        ClaimEvent::ObjectCreated {
            object: object(alpha),
            body: filed,
        },
        merge(apu, homer),
    ] {
        state.apply(&stamped(None, None, event));
    }
    let under = |state: &State, thing| state.children_filed_under(&object(thing));
    assert_eq!(under(&state, homer), [object(alpha)]);
    state.apply(&stamped(None, None, merge(homer, apu)));
    assert_eq!(under(&state, apu), [object(alpha)]);
    assert_eq!(under(&state, homer), []);
}

/// **A bot in a loop of merges heads no chart.** Its manager went along with the first merge, so it
/// has reports and nothing above it, and that must give it none of the rights of a head.
#[test]
fn a_bot_in_a_loop_of_merges_does_not_head_the_chart() {
    let (alpha, beta, gamma, delta) = ("bot:alpha", "bot:beta", "bot:gamma", "bot:delta");
    let mut state = state_of(
        &[alpha, beta, gamma, delta, "bot:assistant"].map(|bot| ("bot", bot)),
        &[],
    );
    for (bot, manager) in [
        (beta, alpha),
        (gamma, alpha),
        (delta, beta),
        ("bot:assistant", alpha),
    ] {
        let placed = format!("{bot}/f1");
        for event in [
            created(&placed, claim("f1", bot, "placed", 1)),
            write(&placed, bot, "reports_to", 1, manager),
        ] {
            state.apply(&stamped(None, None, event));
        }
    }
    let head = EntityId(alpha.into());
    assert_eq!(state.chart_head(), head);
    assert_eq!(state.acting_head().as_ref(), Some(&head));
    for (folded, survivor) in [(beta, gamma), (gamma, beta)] {
        let merge = ClaimEvent::ObjectsMerged {
            folded: object(folded),
            survivor: object(survivor),
            records: Vec::new(),
            writes: Vec::new(),
        };
        state.apply(&stamped(None, None, merge));
    }
    assert_eq!(state.merge_loops().len(), 2);
    assert_eq!(state.chart_head(), head);
    assert_eq!(state.acting_head().as_ref(), Some(&head));
}

/// **A role merged twice into one thing is no loop.**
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
    assert_eq!(state.merge_loops(), Vec::<String>::new());
}

/// **Nor is a role folded into a role.**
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
    assert_eq!(state.merge_loops(), Vec::<String>::new());
}

/// **A view in a loop of merges still answers its question**, and a name no view holds is no view.
#[test]
fn a_view_in_a_loop_of_merges_is_found_and_a_missing_view_is_no_view() {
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
    assert!(now.view_named("alpha").is_ok());
    let missing = now.view_named("omega").err();
    assert!(
        matches!(&missing, Some(MemoryError::Declined(refused)) if refused.code == "NoSuchView"),
        "{missing:?}"
    );
}
