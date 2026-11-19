use super::super::super::tests::{apply, body, claim, created, day, object, replay, write};
use super::super::super::{ClaimEvent, KindId, State};
use super::{RenameRequest, prepare_rename};
use crate::log::claims::Declined;
use crate::memory::types::DeclaredType;
use crate::memory::{EntityId, MemoryError, marked_stored_handle};

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// A thing filed under a permanent key, answering to `handle`.
fn thing(key: &str, handle: &str, name: &str) -> Vec<ClaimEvent> {
    let kind = handle.split_once(':').map_or("thing", |(kind, _)| kind);
    vec![
        ClaimEvent::ObjectCreated {
            object: object(key),
            body: body(kind, name),
        },
        ClaimEvent::AddressBound {
            object: object(key),
            address: handle.to_string(),
        },
    ]
}

fn world() -> State {
    crate::memory::kinds::load_shipped();
    replay(
        &[
            thing("k-homer", "person:homer", "Homer"),
            thing("k-lisa", "person:lisa", "Lisa"),
        ]
        .concat(),
    )
}

fn rename(from: &str, to: &str) -> RenameRequest {
    RenameRequest {
        from: id(from),
        to: id(to),
        parent: None,
        day: day(9),
        token: None,
        reason: None,
    }
}

fn refused(state: &State, request: &RenameRequest) -> MemoryError {
    match prepare_rename(state, &[], request) {
        Err(Declined::Refused(error)) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn shapes(events: &[ClaimEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            ClaimEvent::ObjectRevised { .. } => "revised",
            ClaimEvent::AddressRetired { .. } => "retired",
            ClaimEvent::AddressBound { .. } => "bound",
            _ => "other",
        })
        .collect()
}

/// **A rename writes three events however many records name the thing**, and a
/// read serves every one of them under the new handle once they apply.
#[test]
fn a_rename_of_a_thing_named_a_thousand_times_writes_three_events() {
    let mut state = world();
    let marked = marked_stored_handle("k-homer");
    for n in 0..1000 {
        let record = format!("r{n}");
        apply(
            &mut state,
            &created(&record, claim(&format!("f{n}"), "k-lisa", "mentions", 1)),
        );
        apply(
            &mut state,
            &write(&record, "k-lisa", &format!("friend{n}"), 1, &marked),
        );
    }
    let admitted = prepare_rename(&state, &[], &rename("person:homer", "person:bart"))
        .expect("a free handle is admitted");
    assert_eq!(shapes(&admitted), ["revised", "retired", "bound"]);
    for event in &admitted {
        apply(&mut state, event);
    }
    let served = state.fields_served(&object("k-lisa"), &[]);
    assert_eq!(served.len(), 1000);
    assert!(served.values().all(|value| value == "person:bart"));
    assert_eq!(
        refused(&state, &rename("person:homer", "person:marge")),
        MemoryError::HandleMoved {
            attempted: "person:homer".into(),
            now: "person:bart".into(),
        },
        "the old spelling still says where the thing went"
    );
}

/// **A retype writes the kind with the handle.**
#[test]
fn a_retype_carries_the_new_kind() {
    let state = world();
    let admitted = prepare_rename(&state, &[], &rename("person:homer", "place:springfield"))
        .expect("a free handle is admitted");
    let ClaimEvent::ObjectRevised { body, .. } = &admitted[0] else {
        panic!("the first event is the row");
    };
    assert_eq!(body.kind, KindId("place".into()));
}

/// **Each refusal the store made, in the order it made them.**
#[test]
fn a_rename_is_refused_for_each_fault_it_meets() {
    let state = world();
    assert!(matches!(
        refused(&state, &rename("person:apu", "person:bart")),
        MemoryError::UnknownEntity { attempted, .. } if attempted == "person:apu"
    ));
    assert_eq!(
        refused(&state, &rename("person:homer", "person:homer")),
        MemoryError::NothingToRename {
            attempted: "person:homer".into()
        }
    );
    assert!(matches!(
        prepare_rename(&state, &[], &rename("person:homer", "person:lisa")),
        Err(Declined::Blocked { attempted, .. }) if attempted == id("person:lisa")
    ));
    assert!(matches!(
        prepare_rename(
            &state,
            &[] as &[DeclaredType],
            &RenameRequest {
                parent: Some(id("project:alpha")),
                ..rename("person:homer", "person:bart")
            }
        ),
        Err(Declined::Blocked { attempted, .. }) if attempted == id("project:alpha")
    ));
}

/// **A same-handle call moves only when the parent differs**, and a parent the
/// thing already has is no move whatever spelling names it.
#[test]
fn a_same_handle_call_is_a_move_only_to_another_parent() {
    let mut state = world();
    let mut child = body("person", "Bart");
    child.parent = Some(object("k-homer"));
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("k-bart"),
            body: child,
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("k-bart"),
            address: "person:bart".into(),
        },
    );
    let under = |parent: &str| RenameRequest {
        parent: Some(id(parent)),
        ..rename("person:bart", "person:bart")
    };
    assert_eq!(
        refused(&state, &under("person:homer")),
        MemoryError::NothingToRename {
            attempted: "person:bart".into()
        }
    );
    let moved = prepare_rename(&state, &[], &under("person:lisa")).expect("another parent moves");
    assert_eq!(shapes(&moved), ["revised"]);
}

#[test]
fn engine_issued_handles_are_refused_before_entity_lookup_on_both_sides() {
    let state = world();
    for (from, to, subject, voucher) in [
        ("voucher:alpha", "challenge:beta", "voucher:alpha", true),
        ("challenge:alpha", "voucher:beta", "challenge:alpha", false),
        ("person:homer", "voucher:alpha", "voucher:alpha", true),
        ("person:homer", "challenge:alpha", "challenge:alpha", false),
    ] {
        let expected = if voucher {
            MemoryError::VoucherIssued {
                subject: subject.into(),
            }
        } else {
            MemoryError::ChallengeIssued {
                subject: subject.into(),
            }
        };
        assert_eq!(
            refused(&state, &rename(from, to)),
            expected,
            "{from} -> {to}"
        );
    }
}
