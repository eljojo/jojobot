//! **What a capture of a status, a board's columns or a word's meaning is told.**
//! A status lands whatever word it holds; the lists that name the words are
//! guarded when they are written.

use super::super::tests::{apply, body, claim, created, object, shipped_state, write};
use super::super::{ClaimEvent, ObjectBody, State};
use super::{CaptureRequest, Refusal, prepare};
use crate::memory::MemoryError;
use crate::memory::kinds::WORK_STATUSES;

/// A project with a board of its own and a work item and a project under it, a project and a work item
/// that stand alone, and a topic.
fn world() -> State {
    let mut state = shipped_state();
    for (kind, id, parent) in [
        ("project", "project:alpha", None),
        ("project", "project:beta", None),
        ("project", "project:gamma", Some("project:alpha")),
        ("work", "work:alpha", Some("project:alpha")),
        ("work", "work:beta", Some("project:beta")),
        ("work", "work:gamma", None),
        ("topic", "topic:alpha", None),
    ] {
        apply(
            &mut state,
            &ClaimEvent::ObjectCreated {
                object: object(id),
                body: ObjectBody {
                    parent: parent.map(object),
                    ..body(kind, id)
                },
            },
        );
        apply(
            &mut state,
            &ClaimEvent::AddressBound {
                object: object(id),
                address: id.to_string(),
            },
        );
    }
    // The first project lists a board of its own.
    apply(
        &mut state,
        &created("r-board", claim("f1", "project:alpha", "the board", 1)),
    );
    apply(
        &mut state,
        &write(
            "r-board",
            "project:alpha",
            "columns",
            1,
            "inbox, someday, next, now, waiting, done",
        ),
    );
    state
}

fn sent(subject: &str, fields: &[(&str, &str)]) -> CaptureRequest {
    CaptureRequest {
        fields: fields
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        sets: fields.iter().map(|(key, _)| key.to_string()).collect(),
        ..super::tests::request(subject)
    }
}

#[test]
fn a_status_word_and_a_list_of_the_boards_own_words_land() {
    let state = world();
    let own = "inbox, next release, this release, someday, next, now, waiting, done";
    for (subject, fields) in [
        ("topic:alpha", vec![("columns", "considering, doing")]),
        ("topic:alpha", vec![("columns", own)]),
        ("project:alpha", vec![("columns", own)]),
        // Under a board: a word it lists, and words it does not.
        ("work:alpha", vec![("status", "inbox")]),
        ("work:alpha", vec![("status", "this release")]),
        ("work:alpha", vec![("status", "backlog")]),
        ("work:beta", vec![("status", "waiting")]),
        ("work:gamma", vec![("status", "this release")]),
        ("project:gamma", vec![("status", "backlog")]),
        ("project:beta", vec![("status", "this release")]),
        (
            "project:beta",
            vec![
                ("columns", "considering, someday, next, now, waiting, done"),
                ("status", "considering"),
            ],
        ),
        ("topic:alpha", vec![("status_word/considering", "someday")]),
        ("topic:alpha", vec![("status_word/closed", "done")]),
    ] {
        let answered = prepare(&state, &[], &sent(subject, &fields));
        assert!(answered.is_ok(), "{subject} {fields:?}: {answered:?}");
    }
}

#[test]
fn a_list_that_drops_a_shipped_status_and_a_bad_mapping_are_refused() {
    let state = world();
    let refused = |subject: &str, key: &str, value: &str| match prepare(
        &state,
        &[],
        &sent(subject, &[(key, value)]),
    ) {
        Err(Refusal::BreaksKind(refused)) => refused,
        other => panic!("{subject} {key}={value}: {other:?}"),
    };
    let names_the_five = |wanted: &str| {
        for shipped in WORK_STATUSES {
            assert!(wanted.contains(shipped), "{shipped} is named in: {wanted}");
        }
    };
    for (subject, key, value, kind) in [
        (
            "project:alpha",
            "columns",
            "someday, next, now, done",
            "project",
        ),
        ("topic:alpha", "status_word/pondering", "elsewhere", "topic"),
    ] {
        match refused(subject, key, value) {
            MemoryError::BreaksType {
                name,
                key: named,
                wanted,
                value: given,
                ..
            } => {
                assert_eq!(
                    (name.as_str(), named.as_str(), given.as_str()),
                    (kind, key, value)
                );
                names_the_five(&wanted);
            }
            other => panic!("{key}={value}: {other:?}"),
        }
    }
    for shipped in WORK_STATUSES {
        match refused("topic:alpha", &format!("status_word/{shipped}"), "someday") {
            MemoryError::RemapsShippedWord { word, value } => {
                assert_eq!((word.as_str(), value.as_str()), (shipped, "someday"));
            }
            other => panic!("{shipped}: {other:?}"),
        }
    }
}
