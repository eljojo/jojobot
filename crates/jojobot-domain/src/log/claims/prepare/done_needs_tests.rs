//! **Done is strict over needs.** A write that finishes a thing is refused
//! while anything the thing needs is unfinished; the refusal names each unmet
//! need and mints the token that lets the same write land with a reason.

use crate::testing::*;
use std::collections::{BTreeMap, BTreeSet};

use super::tests::request;
use super::{CaptureRequest, prepare};
use crate::log::claims::tests::{apply, body, claim, created, day, key, object, record, replay};
use crate::log::claims::{ClaimEvent, FieldValue, ObjectBody, State};
use crate::memory::{MemoryError, Provenance, Standing, WriteClass, done_gate};

/// Three works and a promise, and `needs` pairs of (the one that needs, what it
/// needs). Each thing holds a status written by `statuses`.
fn world(needs: &[(&str, &str)], statuses: &[(&str, &str)]) -> State {
    world_mapping(needs, statuses, &[])
}

/// [`world`], with the instance's own record mapping each (word, shipped word) pair,
/// as `status_word/<word>` does. The work called sigma sits under the project.
fn world_mapping(
    needs: &[(&str, &str)],
    statuses: &[(&str, &str)],
    words: &[(&str, &str)],
) -> State {
    let mut events = Vec::new();
    let mut things = vec![
        "project:chi",
        "promise:psi",
        "work:phi",
        "work:sigma",
        "work:tau",
    ];
    if !words.is_empty() {
        things.push(crate::memory::INSTANCE_RECORD);
    }
    for id in things {
        let kind = id.split(':').next().expect("a kind");
        events.push(ClaimEvent::ObjectCreated {
            object: object(id),
            body: ObjectBody {
                parent: (id == "work:sigma").then(|| object("project:chi")),
                ..body(kind, id)
            },
        });
        events.push(ClaimEvent::AddressBound {
            object: object(id),
            address: id.to_string(),
        });
    }
    let mut number = 0;
    let mut hold = |events: &mut Vec<ClaimEvent>, on: &str, held: &str, value: &str| {
        number += 1;
        let id = format!("w{number}");
        // An inference, which an edit may rewrite; a testimony it may not.
        events.push(created(
            &id,
            claim("f1", on, "holds", 1)
                .with_provenance(Provenance::Inference)
                .with_standing(Standing::Open),
        ));
        events.push(ClaimEvent::FieldWritten {
            record: record(&id),
            subject: object(on),
            key: key(held),
            ordinal: 1,
            class: WriteClass::Sets,
            write: FieldValue::Set(value.to_string()),
            targets: if held == "depends_on" {
                vec![object(value)]
            } else {
                Vec::new()
            },
        });
    };
    for (word, shipped) in words {
        let held = format!("{}{word}", crate::memory::kinds::STATUS_WORD);
        hold(&mut events, crate::memory::INSTANCE_RECORD, &held, shipped);
    }
    for (on, word) in statuses {
        hold(&mut events, on, "status", word);
    }
    for (on, needed) in needs {
        hold(&mut events, on, "depends_on", needed);
    }
    let mut state = replay(&events);
    crate::log::claims::tests::declare_shipped_kinds(&mut state);
    state
}

fn setting(subject: &str, key: &str, value: &str) -> CaptureRequest {
    CaptureRequest {
        fields: BTreeMap::from([(key.into(), value.into())]),
        sets: BTreeSet::from([key.to_string()]),
        ..request(subject)
    }
}

/// **Done on work whose need is unfinished is refused**, and the same write on
/// work that needs nothing lands.
#[test]
fn done_is_refused_while_a_need_is_unfinished() {
    let state = world(&[("work:phi", "work:sigma")], &[("work:sigma", "doing")]);
    let refused = prepare(&state, &[], &setting("work:phi", "status", "done"));
    assert!(
        refused.is_err(),
        "done over an unfinished need: {refused:?}"
    );
    assert!(
        prepare(&state, &[], &setting("work:tau", "status", "done")).is_ok(),
        "work that needs nothing is finished freely"
    );
}

/// The unmet needs a refusal names, and the subject it names them under.
fn refused_needs(refused: Result<impl std::fmt::Debug, MemoryError>) -> (String, Vec<String>) {
    match refused {
        Err(MemoryError::UnmetNeeds { subject, needs }) => (subject, needs.into_vec()),
        other => panic!("expected the refusal of unmet needs, got {other:?}"),
    }
}

fn marked_needs(needs: &str) -> State {
    let mut state = world(&[], &[("work:sigma", "now")]);
    let request = CaptureRequest {
        record: record("needs"),
        ..setting("work:phi", "depends_on", needs)
    };
    for event in prepare(&state, &[], &request).unwrap() {
        apply(&mut state, &event);
    }
    state
}

#[test]
fn finishing_work_names_the_current_handle_of_a_renamed_need() {
    let mut state = marked_needs("work:sigma");
    apply(
        &mut state,
        &ClaimEvent::AddressRetired {
            object: object("work:sigma"),
            address: "work:sigma".into(),
            day: day(2),
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("work:sigma"),
            address: "work:atlas-root".into(),
        },
    );
    let (_, needs) = refused_needs(prepare(&state, &[], &setting("work:phi", "status", "done")));
    assert_eq!(needs, ["work:atlas-root (not finished)"]);
}

#[test]
fn finishing_work_names_the_survivor_once_for_two_marks() {
    let mut state = marked_needs("work:tau, work:sigma");
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: object("work:tau"),
            survivor: object("work:sigma"),
            records: vec![],
            writes: vec![],
        },
    );
    let finish = setting("work:phi", "status", "done");
    let refusal = refused_needs(prepare(&state, &[], &finish));
    assert_eq!(refusal.1, ["work:sigma (not finished)"]);
    let held = state.fields(&object("work:phi"), &[]);
    let needs = &held["depends_on"];
    let marks = crate::memory::types::list_items(needs);
    assert_eq!(
        marks
            .into_iter()
            .filter_map(crate::memory::stored_handle_id)
            .collect::<Vec<_>>(),
        ["work:tau", "work:sigma"]
    );
    let served = state.serve_handles("depends_on", needs).unwrap();
    let legacy = world(&[("work:phi", &served)], &[("work:sigma", "now")]);
    assert_eq!(refusal, refused_needs(prepare(&legacy, &[], &finish)));
}

/// **The refusal names every unmet need, each by its handle**, and leaves out the
/// need that is met.
#[test]
fn the_refusal_names_each_unmet_need_and_not_a_met_one() {
    let state = world(
        &[("work:phi", "work:sigma, work:tau, project:chi")],
        &[
            ("work:sigma", "doing"),
            ("work:tau", "done"),
            ("project:chi", "planned"),
        ],
    );
    let (subject, needs) =
        refused_needs(prepare(&state, &[], &setting("work:phi", "status", "done")));
    assert_eq!(subject, "work:phi");
    assert_eq!(needs.len(), 2, "{needs:?}");
    assert!(needs.iter().any(|need| need.starts_with("work:sigma")));
    assert!(needs.iter().any(|need| need.starts_with("project:chi")));
}

/// **A word the instance maps to done finishes the thing as `done` does**, so it is held
/// to the same needs. The thing is finished by the predicate the rest of the system
/// reads, not by the shipped word alone.
#[test]
fn a_status_word_the_instance_maps_to_done_is_held_to_the_needs() {
    let state = world_mapping(
        &[("work:phi", "work:sigma")],
        &[("work:sigma", "doing")],
        &[("complete", "done")],
    );
    assert!(
        matches!(
            prepare(&state, &[], &setting("work:phi", "status", "complete")),
            Err(MemoryError::UnmetNeeds { .. })
        ),
        "a mapped word finishes the work"
    );
    assert!(
        prepare(&state, &[], &setting("work:tau", "status", "complete")).is_ok(),
        "work that needs nothing is finished freely by the mapped word"
    );
    let unmapped = world(&[("work:phi", "work:sigma")], &[("work:sigma", "doing")]);
    assert!(
        prepare(&unmapped, &[], &setting("work:phi", "status", "complete")).is_ok(),
        "a word nothing maps finishes nothing, so nothing is held"
    );
}

/// **Done lands when every need is met.**
#[test]
fn done_lands_when_every_need_is_met() {
    let state = world(&[("work:phi", "work:sigma")], &[("work:sigma", "done")]);
    assert!(prepare(&state, &[], &setting("work:phi", "status", "done")).is_ok());
}

/// **The same write with the refusal's token and a reason lands**; a token for
/// other needs, a blank reason and a missing token each leave it refused.
#[test]
fn the_token_and_a_reason_lift_the_refusal_and_nothing_else_does() {
    let state = world(&[("work:phi", "work:sigma")], &[("work:sigma", "doing")]);
    let (subject, needs) =
        refused_needs(prepare(&state, &[], &setting("work:phi", "status", "done")));
    let token = crate::memory::done_gate::unmet_needs_token(&subject, &needs);
    let with = |token: &str, reason: &str| CaptureRequest {
        needs_override: Some(done_gate::Override {
            token: token.to_string(),
            reason: reason.to_string(),
        }),
        ..setting("work:phi", "status", "done")
    };
    assert!(prepare(&state, &[], &with(&token, "shipped without it")).is_ok());
    for (name, sent) in [
        ("a blank reason", with(&token, "   ")),
        ("a token for other needs", {
            let other = crate::memory::done_gate::unmet_needs_token(&subject, &["x".into()]);
            with(&other, "shipped without it")
        }),
        ("a token for another thing", {
            let other = crate::memory::done_gate::unmet_needs_token("work:tau", &needs);
            with(&other, "shipped without it")
        }),
    ] {
        assert!(
            matches!(
                prepare(&state, &[], &sent),
                Err(MemoryError::UnmetNeeds { .. })
            ),
            "{name} lifts nothing"
        );
    }
}

/// **A project is finished like work**, and a write that does not finish the thing
/// is not held to its needs.
#[test]
fn a_project_is_held_and_a_write_that_does_not_finish_is_not() {
    let state = world(&[("project:chi", "work:sigma")], &[("work:sigma", "doing")]);
    assert!(matches!(
        prepare(&state, &[], &setting("project:chi", "status", "done")),
        Err(MemoryError::UnmetNeeds { .. })
    ));
    assert!(
        prepare(&state, &[], &setting("project:chi", "status", "doing")).is_ok(),
        "a move that is not done is not held"
    );
}

/// **A promise is held when it ends**, and an open promise is not.
#[test]
fn ending_a_promise_is_refused_while_a_need_is_unmet() {
    let state = world(&[("promise:psi", "work:sigma")], &[("work:sigma", "doing")]);
    // A promise answers to a carrier once it holds its day, so the write gives both.
    let ends = CaptureRequest {
        fields: BTreeMap::from([
            ("promised_by".to_string(), "2026-12-01".to_string()),
            ("ended".to_string(), "delivered".to_string()),
        ]),
        sets: BTreeSet::from(["promised_by".to_string(), "ended".to_string()]),
        ..request("promise:psi")
    };
    assert!(matches!(
        prepare(&state, &[], &ends),
        Err(MemoryError::UnmetNeeds { .. })
    ));
    let opens = CaptureRequest {
        fields: BTreeMap::from([("promised_by".to_string(), "2026-12-01".to_string())]),
        sets: BTreeSet::from(["promised_by".to_string()]),
        ..request("promise:psi")
    };
    assert!(
        prepare(&state, &[], &opens).is_ok(),
        "an open promise is not held"
    );
}

/// **A parent's done gates nothing below it** (rule 768): finishing a project does
/// not look at the work filed under it.
#[test]
fn finishing_a_project_does_not_read_the_work_below_it() {
    let state = world(&[], &[("work:sigma", "doing")]);
    assert_eq!(
        state
            .object(&object("work:sigma"))
            .and_then(|body| body.parent.clone()),
        Some(object("project:chi")),
        "the unfinished work really sits under the project"
    );
    assert!(prepare(&state, &[], &setting("project:chi", "status", "done")).is_ok());
}

/// **An edit that finishes the thing is held the same way**, and lands with the token
/// and a reason in the patch's own override.
#[test]
fn an_edit_that_finishes_a_thing_is_held_and_lifted_by_the_patch_override() {
    use super::{PatchRequest, prepare_patch};

    let state = world(&[("work:phi", "work:sigma")], &[("work:sigma", "doing")]);
    let edit = |needs_override| PatchRequest {
        address: "work:phi#f1".to_string(),
        patch: build_fact_patch()
            .with_fields(BTreeMap::from([("status".to_string(), "done".to_string())]))
            .with_sets(BTreeSet::from(["status".to_string()]))
            .with_needs_override(needs_override),
        door: request("work:phi").door,
        retraction: false,
    };
    let first = prepare_patch(&state, &[], &edit(None));
    let Err(MemoryError::UnmetNeeds { subject, needs }) = first else {
        panic!("the edit that finishes the thing is refused, got {first:?}");
    };
    let token = crate::memory::done_gate::unmet_needs_token(&subject, &needs);
    let lifted = edit(Some(done_gate::Override {
        token,
        reason: "shipped without it".to_string(),
    }));
    assert!(prepare_patch(&state, &[], &lifted).is_ok());
}
