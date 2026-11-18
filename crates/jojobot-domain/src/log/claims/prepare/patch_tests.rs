//! **The order an edit meets its refusals in, and what it admits.** Each row of
//! the table sends a request with the faults named and reads which one comes
//! back first.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{archived, body, claim, created, object, replay, write};
use super::super::{ClaimBody, ClaimEvent, ObjectBody, State};
use super::{Door, PatchRequest, Refusal, prepare_patch};
use crate::actor::Actor;
use crate::memory::{Edge, EdgeShape, EntityId, FactPatch, MemoryError, Provenance, Standing};

fn thing(id: &str) -> Vec<ClaimEvent> {
    vec![
        ClaimEvent::ObjectCreated {
            object: object(id),
            body: ObjectBody {
                ..body("thing", id)
            },
        },
        ClaimEvent::AddressBound {
            object: object(id),
            address: id.to_string(),
        },
    ]
}

/// `alpha` holds a live claim `f1` that set `colour`, and a claim `f2` already
/// archived.
fn world() -> State {
    crate::memory::kinds::load_shipped();
    let mut events = thing("thing:alpha");
    events.push(created("r1", claim("f1", "thing:alpha", "first", 1)));
    events.push(write("r1", "thing:alpha", "colour", 1, "red"));
    events.push(created("r2", claim("f2", "thing:alpha", "second", 1)));
    events.push(archived("r2", "f2", "thing:alpha"));
    events.push(created(
        "r3",
        ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim("f3", "thing:alpha", "third", 1)
        },
    ));
    events.push(write("r3", "thing:alpha", "size", 1, "small"));
    replay(&events)
}

fn request(address: &str, patch: FactPatch) -> PatchRequest {
    PatchRequest {
        address: address.to_string(),
        patch,
        door: Door {
            actor: Actor::Operator,
            owned_keys: BTreeSet::new(),
            owner_revoked: false,
            measures: Default::default(),
            runs: BTreeMap::new(),
            run: None,
            aged_before: None,
        },
        lease: None,
    }
}

/// A case: its name, the request, and what the refusal must be.
type Row = (&'static str, PatchRequest, fn(&Refusal) -> bool);

fn reworded(content: &str) -> FactPatch {
    FactPatch {
        content: Some(content.to_string()),
        provenance: Some(Provenance::Inference),
        ..FactPatch::default()
    }
}

/// **A request with two faults is told the first one the order names.** Each row
/// breaks the rule in its first column and the rule in its second, and the answer
/// is the first.
#[test]
fn an_edit_with_two_faults_is_told_the_first_in_the_order() {
    let state = world();
    let nowhere = EntityId("thing:sigma".to_string());
    let edge_to_nowhere = Edge {
        shape: EdgeShape::About,
        object: nowhere,
    };
    //   (name, request, the refusal that must come back)
    let rows: Vec<Row> = vec![
        (
            "an edge to nothing, on an address that names nothing: the edge",
            request(
                "thing:omega#f1",
                FactPatch {
                    edge: Some(edge_to_nowhere.clone()),
                    ..reworded("x")
                },
            ),
            |refusal| matches!(refusal, Refusal::UnknownEdgeObject(..)),
        ),
        (
            "an archived claim, on a stale revision: the archive",
            request(
                "thing:alpha#f2",
                FactPatch {
                    expected_revision: Some(9),
                    ..reworded("x")
                },
            ),
            |refusal| {
                matches!(
                    refusal,
                    Refusal::Invalid(MemoryError::NotRetractable { .. })
                )
            },
        ),
        (
            "a stale revision, on words sent with no provenance: the revision",
            request(
                "thing:alpha#f1",
                FactPatch {
                    expected_revision: Some(9),
                    content: Some("x".to_string()),
                    ..FactPatch::default()
                },
            ),
            |refusal| matches!(refusal, Refusal::Invalid(MemoryError::StaleRevision { .. })),
        ),
        (
            "testimony rewritten by another run, on words with no provenance: testimony",
            request(
                "thing:alpha#f1",
                FactPatch {
                    content: Some("x".to_string()),
                    session: Some("other".to_string()),
                    ..FactPatch::default()
                },
            ),
            |refusal| {
                matches!(
                    refusal,
                    Refusal::Invalid(MemoryError::TestimonyRewritten { .. })
                )
            },
        ),
    ];
    for (name, sent, expected) in rows {
        let answered = prepare_patch(&state, &[], &sent);
        match answered {
            Err(refusal) => assert!(expected(&refusal), "{name}: {refusal:?}"),
            Ok(events) => panic!("{name}: admitted {events:?}"),
        }
    }
}

/// **An address that names nothing is told apart**: a handle nothing holds is
/// not a claim nothing holds.
#[test]
fn an_address_is_refused_as_a_missing_handle_or_a_missing_claim() {
    let state = world();
    assert!(matches!(
        prepare_patch(&state, &[], &request("thing:omega#f1", reworded("x"))),
        Err(Refusal::UnknownSourceHome(_))
    ));
    assert!(matches!(
        prepare_patch(&state, &[], &request("thing:alpha#f9", reworded("x"))),
        Err(Refusal::UnknownSourceClaim(_))
    ));
}

/// **An edit of words appends one revision and no write of a key**, and an edit of a
/// key appends the write at the next place of the key's stream.
#[test]
fn an_admitted_edit_is_one_revision_and_the_writes_of_the_keys_it_names() {
    let state = world();
    let sent = request(
        "thing:alpha#f3",
        FactPatch {
            fields: [("size".to_string(), "large".to_string())].into(),
            sets: ["size".to_string()].into(),
            ..reworded("second thoughts")
        },
    );
    let events = prepare_patch(&state, &[], &sent).expect("an own claim is edited by the operator");
    assert!(matches!(
        &events[0],
        ClaimEvent::RecordRevised { claim, .. } if claim.content == "second thoughts"
    ));
    assert!(matches!(
        &events[1],
        ClaimEvent::FieldWritten { ordinal: 2, .. }
    ));
    assert_eq!(events.len(), 2);
    let words_only = prepare_patch(&state, &[], &request("thing:alpha#f3", reworded("again")))
        .expect("words alone are admitted");
    assert_eq!(words_only.len(), 1);
}
