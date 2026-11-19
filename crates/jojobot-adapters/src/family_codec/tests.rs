//! What the shared family codec writes and reads. The golden table pins the exact bytes
//! of one event of every kind: a change to a payload is a change to these bytes, and so a
//! representation change that must be made on purpose.

use jiff::Timestamp;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::mail::{
    BoxId, Cause, Imported, ImportedState, ImportedStep, MailEvent, Posted, PushEnd, PushOutcome,
    RawCell, To, Transition, Unreadable,
};
use jojobot_domain::mailbox::{MailboxName, MessageId, MessageState, TakenBy};

use super::*;

fn at() -> Timestamp {
    Timestamp::from_second(1_700_000_000).expect("a moment")
}

fn posted() -> Posted {
    Posted {
        message: MessageId("m1".into()),
        box_id: BoxId("box-alpha".into()),
        sender: ObjectId("obj-beta".into()),
        recipient: ObjectId("obj-alpha".into()),
        subject: Some("a subject".into()),
        body: "a body".into(),
        in_reply_to: None,
        thread_root: MessageId("m1".into()),
        supersedes: None,
        sent_at: at(),
        sender_mail_waiting_at_send: Some(2),
        posted_by_session: None,
    }
}

/// One event of every kind, and the bytes it is written as.
fn every_kind() -> Vec<(MailEvent, &'static str)> {
    vec![
        (
            MailEvent::MailboxCreated {
                box_id: BoxId("box-alpha".into()),
                name: MailboxName("alpha".into()),
                owner: ObjectId("obj-alpha".into()),
            },
            r#"{"event_kind":"MailMailboxCreated","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxCreated":{"box_id":"box-alpha","name":"alpha","owner":"obj-alpha"}}}"#,
        ),
        (
            MailEvent::MailboxRepointed {
                box_id: BoxId("box-alpha".into()),
                from_owner: ObjectId("obj-alpha".into()),
                to_owner: ObjectId("obj-gamma".into()),
                name_after: MailboxName("gamma".into()),
            },
            r#"{"event_kind":"MailMailboxRepointed","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxRepointed":{"box_id":"box-alpha","from_owner":"obj-alpha","to_owner":"obj-gamma","name_after":"gamma"}}}"#,
        ),
        (
            MailEvent::MessagePosted(Box::new(posted())),
            r#"{"event_kind":"MailMessagePosted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessagePosted":{"message":"m1","box_id":"box-alpha","sender":"obj-beta","recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null}}}"#,
        ),
        (
            MailEvent::MessageTransitioned(Transition {
                message: MessageId("m1".into()),
                from: MessageState::New,
                to: To::Read,
                by_box: Some(BoxId("box-alpha".into())),
                taker: Some(TakenBy::Posting),
                notes: None,
                reason: None,
                at: at(),
                cause: Cause::Explicit,
            }),
            r#"{"event_kind":"MailMessageTransitioned","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageTransitioned":{"message":"m1","from":"new","to":"Read","by_box":"box-alpha","taker":"posting","notes":null,"reason":null,"at":"2023-11-14T22:13:20Z","cause":"Explicit"}}}"#,
        ),
        (
            MailEvent::PushQueued {
                message: MessageId("m1".into()),
                due_at: at(),
            },
            r#"{"event_kind":"MailPushQueued","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushQueued":{"message":"m1","due_at":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::PushAttempted {
                message: MessageId("m1".into()),
                attempt: 1,
                outcome: PushOutcome::Failed,
                at: at(),
                next_due: Some(at()),
            },
            r#"{"event_kind":"MailPushAttempted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushAttempted":{"message":"m1","attempt":1,"outcome":"Failed","at":"2023-11-14T22:13:20Z","next_due":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::PushFinished {
                message: MessageId("m1".into()),
                outcome: PushEnd::Withdrawn,
                at: at(),
            },
            r#"{"event_kind":"MailPushFinished","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushFinished":{"message":"m1","outcome":"Withdrawn","at":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::MessageImported(Box::new(Imported {
                posted: posted(),
                state: ImportedState::Quarantined {
                    by: "alpha".into(),
                    reason: "set aside".into(),
                    at: Some(at()),
                },
                taken_by: Some(TakenBy::Reading),
                notes: Some("a note".into()),
                history: vec![ImportedStep {
                    ordinal: 1,
                    from: Some(MessageState::New),
                    to: To::Read,
                    by_box: Some("alpha".into()),
                    notes: None,
                    reason: None,
                    session: Some("run-one".into()),
                    at: at(),
                }],
            })),
            r#"{"event_kind":"MailMessageImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageImported":{"posted":{"message":"m1","box_id":"box-alpha","sender":"obj-beta","recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null},"state":{"Quarantined":{"by":"alpha","reason":"set aside","at":"2023-11-14T22:13:20Z"}},"taken_by":"reading","notes":"a note","history":[{"ordinal":1,"from":"new","to":"Read","by_box":"alpha","notes":null,"reason":null,"session":"run-one","at":"2023-11-14T22:13:20Z"}]}}}"#,
        ),
        (
            MailEvent::UnreadableImported(Box::new(Unreadable {
                card: MessageId("u1".into()),
                box_id: None,
                raw: vec![RawCell {
                    column: "body".into(),
                    value: None,
                }],
                why: "no body".into(),
            })),
            r#"{"event_kind":"MailUnreadableImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"UnreadableImported":{"card":"u1","box_id":null,"raw":[{"column":"body","value":null}],"why":"no body"}}}"#,
        ),
        (
            MailEvent::MailImportCompleted,
            r#"{"event_kind":"MailMailImportCompleted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":"MailImportCompleted"}"#,
        ),
    ]
}

#[test]
fn the_bytes_of_every_kind_are_pinned() {
    for (event, golden) in every_kind() {
        let bytes = encode(&event, at()).expect("an event encodes");
        let text = String::from_utf8(bytes).expect("the bytes are text");
        assert_eq!(text, golden, "the bytes of {}", event.kind());
    }
}

#[test]
fn every_kind_reads_back_as_it_was_written() {
    for (event, _) in every_kind() {
        let bytes = encode(&event, at()).expect("an event encodes");
        let back: Option<MailEvent> = decode_own(&bytes).expect("an event decodes");
        assert_eq!(back, Some(event));
    }
}

#[test]
fn another_familys_kind_is_not_this_familys_and_an_unknown_mail_kind_is_an_error() {
    let other = br#"{"event_kind":"TeachingRecorded","meaning_version":1,"payload":{}}"#;
    assert_eq!(decode_own::<MailEvent>(other), Ok(None));

    let (event, _) = every_kind().remove(0);
    let bytes = encode(&event, at()).expect("encodes");
    let text = String::from_utf8(bytes).expect("text");
    // A kind of this family this build does not know is an error, never skipped.
    let unknown = text.replace("MailMailboxCreated", "MailSomethingNew");
    assert!(decode_own::<MailEvent>(unknown.as_bytes()).is_err());
    // A meaning this build does not read is an error too.
    let newer = text.replace("\"meaning_version\":1", "\"meaning_version\":2");
    assert_eq!(
        decode_own::<MailEvent>(newer.as_bytes()),
        Err(CodecError::Unknown("MailMailboxCreated".into(), 2))
    );
    // Bytes that are no event at all are unreadable.
    assert!(matches!(
        decode_own::<MailEvent>(b"not json"),
        Err(CodecError::Unreadable(_))
    ));
}
