//! Admission uses the interpreter's structural rules, including within one batch.

use super::tests::*;
use super::*;
use crate::log::projection::{self, Member};
use crate::log::{Event, Position};
use crate::mailbox::{MailboxName, MessageState};

fn member(payload: MailEvent) -> Member {
    Member::Mail(Event {
        event_kind: String::new(),
        meaning_version: 0,
        actor: Some(crate::actor::Actor::System("jojobot".into())),
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: Some(at(1)),
        imported_source_time: None,
        payload,
    })
}

fn agreement(prefix: &[MailEvent], batch: &[MailEvent], expected: Result<(), ApplyError>) {
    let live = projection::State {
        mail: state_after(prefix).into(),
        ..Default::default()
    };
    let before = (*live.mail).clone();
    let members: Vec<_> = batch.iter().cloned().map(member).collect();
    let checked = match live.check_members(&members) {
        Ok(()) => Ok(()),
        Err(projection::CheckError::Mail(error)) => Err(error),
        Err(other) => panic!("mail admission returned another family's error: {other}"),
    };
    let mut applied = before.clone();
    let interpreted = members.iter().try_for_each(|event| {
        let Member::Mail(event) = event else {
            unreachable!()
        };
        applied.apply_in_run(&event.payload, None, Position(0))
    });
    assert_eq!(interpreted, expected, "prefix={prefix:?}, batch={batch:?}");
    assert_eq!(checked, interpreted, "prefix={prefix:?}, batch={batch:?}");
    assert_eq!(
        *live.mail, before,
        "admission must leave the borrowed State alone"
    );
}

fn repoint(id: &str, name: &str) -> MailEvent {
    MailEvent::MailboxRepointed {
        box_id: box_id(id),
        from_owner: obj(&format!("bot:{id}")),
        to_owner: obj(&format!("bot:{name}")),
        name_after: MailboxName(name.into()),
    }
}

fn unreadable(id: &str, name: Option<&str>) -> MailEvent {
    MailEvent::UnreadableImported(Box::new(Unreadable {
        card: message(id),
        box_id: name.map(box_id),
        raw: vec![RawCell {
            column: "body".into(),
            value: None,
        }],
        why: "no body".into(),
    }))
}

fn attempted(id: &str) -> MailEvent {
    MailEvent::PushAttempted {
        message: message(id),
        attempt: 1,
        outcome: PushOutcome::Failed,
        at: at(20),
        next_due: Some(at(30)),
    }
}

fn finished(id: &str) -> MailEvent {
    MailEvent::PushFinished {
        message: message(id),
        outcome: PushEnd::Sent,
        at: at(40),
    }
}

#[test]
fn admission_mail_errors_agree_with_apply_from_state_and_within_a_batch() {
    let held = || vec![created("alpha"), post("m1", "alpha", 1)];
    let superseded = moved("m1", MessageState::Superseded, To::Read, 2);
    let superseded_error = state_after(&held()).apply(&superseded).unwrap_err();
    assert!(matches!(superseded_error, ApplyError::WrongState { .. }));
    let cases = [
        (
            held(),
            post("m1", "beta", 2),
            ApplyError::UnknownBox(box_id("beta")),
        ),
        (
            vec![created("alpha")],
            repoint("beta", "gamma"),
            ApplyError::UnknownBox(box_id("beta")),
        ),
        (
            vec![created("alpha")],
            moved("m1", MessageState::New, To::Read, 2),
            ApplyError::UnknownMessage(message("m1")),
        ),
        (
            vec![created("alpha")],
            MailEvent::PushQueued {
                message: message("m1"),
                due_at: at(2),
            },
            ApplyError::UnknownMessage(message("m1")),
        ),
        (
            held(),
            attempted("m1"),
            ApplyError::UnknownMessage(message("m1")),
        ),
        (
            held(),
            finished("m1"),
            ApplyError::UnknownMessage(message("m1")),
        ),
        (
            vec![created("alpha")],
            created("alpha"),
            ApplyError::BoxHeld(box_id("alpha")),
        ),
        (
            vec![created("alpha")],
            MailEvent::MailboxCreated {
                box_id: box_id("beta"),
                name: MailboxName("alpha".into()),
                owner: obj("bot:beta"),
            },
            ApplyError::NameHeld(MailboxName("alpha".into())),
        ),
        (
            held(),
            post("m1", "alpha", 2),
            ApplyError::MessageHeld(message("m1")),
        ),
        (
            held(),
            unreadable("m1", Some("beta")),
            ApplyError::MessageHeld(message("m1")),
        ),
        (
            vec![created("alpha"), unreadable("u1", Some("alpha"))],
            unreadable("u1", Some("beta")),
            ApplyError::MessageHeld(message("u1")),
        ),
        (
            vec![created("alpha")],
            unreadable("u1", Some("beta")),
            ApplyError::UnknownBox(box_id("beta")),
        ),
        (
            held(),
            moved("m1", MessageState::Read, To::Processed, 2),
            ApplyError::WrongState {
                message: message("m1"),
                held: "New".into(),
            },
        ),
        (held(), superseded, superseded_error),
        (
            vec![
                created("alpha"),
                post("m1", "alpha", 1),
                moved("m1", MessageState::New, To::Read, 2),
            ],
            moved("m1", MessageState::New, To::Processed, 3),
            ApplyError::WrongState {
                message: message("m1"),
                held: "Read".into(),
            },
        ),
        (
            vec![
                created("alpha"),
                post("m1", "alpha", 1),
                moved("m1", MessageState::New, To::Read, 2),
                moved("m1", MessageState::Read, To::Processed, 3),
            ],
            moved("m1", MessageState::Read, To::Quarantined, 4),
            ApplyError::WrongState {
                message: message("m1"),
                held: "Processed".into(),
            },
        ),
        (
            vec![
                created("alpha"),
                post("m1", "alpha", 1),
                moved("m1", MessageState::New, To::Quarantined, 2),
            ],
            moved("m1", MessageState::New, To::Read, 3),
            ApplyError::WrongState {
                message: message("m1"),
                held: "Quarantined".into(),
            },
        ),
    ];
    for (prefix, invalid, error) in cases {
        for split in 0..=prefix.len() {
            let batch: Vec<_> = prefix[split..]
                .iter()
                .cloned()
                .chain([invalid.clone()])
                .collect();
            agreement(&prefix[..split], &batch, Err(error.clone()));
        }
    }
}

#[test]
fn admission_mail_accepts_dependent_events_and_the_interpreters_name_and_id_rules() {
    let mut replacement = posted("m2", "alpha", 2);
    replacement.supersedes = Some(message("m1"));
    let mut events = vec![
        created("alpha"),
        post("m1", "alpha", 1),
        MailEvent::MessagePosted(Box::new(replacement)),
        moved("m1", MessageState::New, To::Read, 3),
        moved("m1", MessageState::Read, To::Processed, 4),
        MailEvent::PushQueued {
            message: message("m2"),
            due_at: at(10),
        },
        attempted("m2"),
        finished("m2"),
        attempted("m2"),
        unreadable("u1", None),
        post("u1", "alpha", 5),
        created("gamma"),
        repoint("alpha", "beta"),
        repoint("gamma", "beta"),
        repoint("alpha", "delta"),
        created("beta"),
        unreadable("u2", Some("alpha")),
    ];
    for (id, state) in [
        ("u2", ImportedState::New),
        ("m3", ImportedState::Read),
        ("m4", ImportedState::Processed),
        (
            "m5",
            ImportedState::Quarantined {
                by: "bot:alpha".into(),
                reason: "set aside".into(),
                at: Some(at(6)),
            },
        ),
    ] {
        events.push(MailEvent::MessageImported(Box::new(Imported {
            posted: posted(id, "alpha", 6),
            state,
            taken_by: None,
            notes: None,
            history: Vec::new(),
        })));
    }
    events.push(MailEvent::MailImportCompleted);
    events.extend([
        moved("u2", MessageState::New, To::Read, 7),
        moved("m3", MessageState::Read, To::Processed, 8),
        moved("m4", MessageState::Processed, To::Quarantined, 9),
    ]);
    for split in 0..=events.len() {
        agreement(&events[..split], &events[split..], Ok(()));
    }
}
