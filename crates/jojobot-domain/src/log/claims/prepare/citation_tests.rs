use super::super::tests::{
    apply, archived, body, claim, created, day, declare_shipped_kinds, object, record, replay,
};
use super::{CaptureRequest, Declined, PatchRequest, State, prepare, prepare_patch};
use crate::log::claims::ClaimEvent;
use crate::memory::{FactAddress, FactPatch, MemoryError};

fn world() -> State {
    let mut events = Vec::new();
    for home in ["thing:alpha", "thing:beta"] {
        events.push(ClaimEvent::ObjectCreated {
            object: object(home),
            body: body("thing", home),
        });
        events.push(ClaimEvent::AddressBound {
            object: object(home),
            address: home.into(),
        });
    }
    events.extend([
        created("r1", claim("f1", "thing:alpha", "source", 1)),
        created("r2", claim("f2", "thing:alpha", "old source", 1)),
        archived("r2", "f2", "thing:alpha"),
        created("r3", claim("f3", "thing:alpha", "target", 1)),
    ]);
    let mut state = replay(&events);
    declare_shipped_kinds(&mut state);
    state
}

/// A citation resolves to a live or archived claim at either write door. An
/// absent claim names the claims that exist; an absent home is an entity miss.
fn citation_table(edit: bool) {
    let state = world();
    for (source, expected) in [
        ("thing:alpha#f1", Some("r1")),
        ("thing:alpha#f2", Some("r2")),
        ("thing:alpha#f99", None),
        ("thing:gamma#f1", None),
    ] {
        let sent = super::tests::request("thing:alpha");
        let answered = if edit {
            prepare_patch(
                &state,
                &[],
                &PatchRequest {
                    address: "thing:alpha#f3".into(),
                    patch: FactPatch {
                        derived_from: Some(FactAddress::parse(source).expect("an address")),
                        ..FactPatch::default()
                    },
                    door: sent.door,
                    today: day(3),
                    retraction: false,
                },
            )
        } else {
            prepare(
                &state,
                &[],
                &CaptureRequest {
                    derived_from: Some(source.into()),
                    ..sent
                },
            )
        };
        match expected {
            Some(id) => {
                let events = answered
                    .unwrap_or_else(|error| panic!("edit={edit}, source={source}: {error:?}"));
                let derived = events.iter().find_map(|event| match event {
                    ClaimEvent::RecordCreated { claim, .. }
                    | ClaimEvent::RecordRevised { claim, .. } => claim.derived_from.as_ref(),
                    _ => None,
                });
                assert_eq!(derived, Some(&record(id)), "edit={edit}, source={source}");
                let mut after = state.clone();
                for event in events {
                    apply(&mut after, &event);
                }
                let fact = after
                    .fact(&record(if edit { "r3" } else { "new" }))
                    .expect("the written claim reads");
                assert_eq!(
                    fact.derived_from.as_ref().map(ToString::to_string),
                    Some(source.into())
                );
            }
            None => {
                let refused = answered.expect_err("a missing source writes no events");
                match refused.declined(&state) {
                    Declined::Refused(MemoryError::UnknownFact { attempted, nearest }) => {
                        assert_eq!(attempted, "thing:alpha#f99");
                        assert!(nearest.contains(&"thing:alpha#f1".to_string()));
                    }
                    Declined::Refused(MemoryError::UnknownEntity { attempted, .. }) => {
                        assert_eq!(attempted, "thing:gamma");
                    }
                    other => panic!("edit={edit}, source={source}: {other:?}"),
                }
            }
        }
    }
}

#[test]
fn citations_at_capture_resolve_or_name_the_missing_source() {
    citation_table(false);
}

#[test]
fn citations_at_edit_resolve_or_name_the_missing_source() {
    citation_table(true);
}
