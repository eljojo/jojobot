//! What the codec writes and reads of the enveloped families. The golden table pins the exact bytes
//! of one event of every kind: a change to a payload is a change to these bytes, and so a
//! representation change that must be made on purpose.

use jiff::Timestamp;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::mail::{
    Imported, ImportedState, MailEvent, Posted, PushEnd, PushOutcome, RawCell, Sender, Step, To,
    Transition, Unreadable,
};
use jojobot_domain::mailbox::{MessageId, MessageState, TakenBy};

use jojobot_domain::log::Event;

use super::*;

fn at() -> Timestamp {
    Timestamp::from_second(1_700_000_000).expect("a moment")
}

fn posted() -> Posted {
    Posted {
        message: MessageId("m1".into()),
        sender: Sender::Object(ObjectId("obj-beta".into())),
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

pub(crate) fn envelope(payload: MailEvent) -> Event<MailEvent> {
    Event {
        event_kind: format!("Mail{}", payload.kind()),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(at()),
        imported_source_time: None,
        payload,
    }
}

/// One event of every kind, and the bytes it is written as.
pub(crate) fn every_kind() -> Vec<(MailEvent, &'static str)> {
    vec![
        (
            MailEvent::MailboxCreated {
                box_id: "box-alpha".into(),
                owner: ObjectId("obj-alpha".into()),
            },
            r#"{"event_kind":"MailMailboxCreated","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxCreated":{"box_id":"box-alpha","owner":"obj-alpha"}}}"#,
        ),
        (
            MailEvent::MailboxRepointed {
                from_owner: ObjectId("obj-alpha".into()),
                to_owner: ObjectId("obj-gamma".into()),
            },
            r#"{"event_kind":"MailMailboxRepointed","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxRepointed":{"from_owner":"obj-alpha","to_owner":"obj-gamma"}}}"#,
        ),
        (
            MailEvent::MessagePosted(Box::new(posted())),
            r#"{"event_kind":"MailMessagePosted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessagePosted":{"message":"m1","sender":{"Object":"obj-beta"},"recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null}}}"#,
        ),
        (
            MailEvent::MessageTransitioned(Transition {
                message: MessageId("m1".into()),
                from: MessageState::New,
                to: To::Read,
                taker: Some(TakenBy::Posting),
                notes: None,
                reason: None,
                at: at(),
            }),
            r#"{"event_kind":"MailMessageTransitioned","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageTransitioned":{"message":"m1","from":"new","to":"Read","taker":"posting","notes":null,"reason":null,"at":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::PushQueued {
                message: MessageId("m1".into()),
                due_at: at(),
            },
            r#"{"event_kind":"MailPushQueued","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushQueued":{"message":"m1","due_at":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::PushAttempted {
                message: MessageId("m1".into()),
                attempt: 1,
                outcome: PushOutcome::Failed,
                at: at(),
                next_due: Some(at()),
            },
            r#"{"event_kind":"MailPushAttempted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushAttempted":{"message":"m1","attempt":1,"outcome":"Failed","at":"2023-11-14T22:13:20Z","next_due":"2023-11-14T22:13:20Z"}}}"#,
        ),
        (
            MailEvent::PushFinished {
                message: MessageId("m1".into()),
                outcome: PushEnd::Withdrawn,
                at: at(),
            },
            r#"{"event_kind":"MailPushFinished","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushFinished":{"message":"m1","outcome":"Withdrawn","at":"2023-11-14T22:13:20Z"}}}"#,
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
                history: vec![Step {
                    ordinal: Some(1),
                    from: Some(MessageState::New),
                    to: To::Read,
                    notes: None,
                    reason: None,
                    session: Some("run-one".into()),
                    at: at(),
                }],
            })),
            r#"{"event_kind":"MailMessageImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageImported":{"posted":{"message":"m1","sender":{"Object":"obj-beta"},"recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null},"state":{"Quarantined":{"by":"alpha","reason":"set aside","at":"2023-11-14T22:13:20Z"}},"taken_by":"reading","notes":"a note","history":[{"ordinal":1,"from":"new","to":"Read","notes":null,"reason":null,"session":"run-one","at":"2023-11-14T22:13:20Z"}]}}}"#,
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
            r#"{"event_kind":"MailUnreadableImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"UnreadableImported":{"card":"u1","box_id":null,"raw":[{"column":"body","value":null}],"why":"no body"}}}"#,
        ),
        (
            MailEvent::MailImportCompleted,
            r#"{"event_kind":"MailMailImportCompleted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":"MailImportCompleted"}"#,
        ),
    ]
}

#[test]
fn the_bytes_of_every_kind_are_pinned() {
    for (event, golden) in every_kind() {
        let event = envelope(event);
        let bytes = encode_own(&event);
        let text = String::from_utf8(bytes).expect("the bytes are text");
        assert_eq!(text, golden, "the bytes of {}", event.payload.kind());
    }
}

/// **What the build before this one stored still reads.** It wrote more about a message than this
/// one keeps, and a box was a thing with a name. Each of its events reads as the event of the
/// same kind here.
#[test]
fn what_the_build_before_stored_reads_as_the_events_of_this_one() {
    assert_eq!(STORED_BEFORE.len(), every_kind().len());
    for (stored, (event, _)) in STORED_BEFORE.iter().zip(every_kind()) {
        let back = decode_own::<MailEvent>(stored.as_bytes())
            .expect("a stored event decodes")
            .expect("it is a mail event");
        assert_eq!(back.payload, event, "{stored}");
    }
}

#[test]
fn every_kind_reads_back_as_it_was_written() {
    for (event, _) in every_kind() {
        let event = envelope(event);
        let bytes = encode_own(&event);
        let back: Option<Event<MailEvent>> = decode_own(&bytes).expect("an event decodes");
        assert_eq!(back, Some(event));
    }
}

#[test]
fn a_decoded_mail_envelope_keeps_the_run_on_its_applied_history() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::{RequestId, RunId, SessionCardId};
    use jojobot_domain::memory::EntityId;

    let written = Event {
        event_kind: "MailMessageTransitioned".into(),
        meaning_version: 1,
        actor: Some(Actor::Bot(EntityId("bot:alpha".into()))),
        run: Some(RunId("run-one".into())),
        session_card: Some(SessionCardId("alpha".into())),
        request: Some(RequestId("beta".into())),
        occurred_at: Some(at() - jiff::SignedDuration::from_secs(1)),
        written_at: Some(at()),
        imported_source_time: Some(at() - jiff::SignedDuration::from_secs(2)),
        payload: MailEvent::MessageTransitioned(Transition {
            message: MessageId("m1".into()),
            from: MessageState::New,
            to: To::Read,
            taker: Some(TakenBy::Reading),
            notes: None,
            reason: None,
            at: at(),
        }),
    };
    let bytes = encode_own(&written);
    let decoded = decode_own::<MailEvent>(&bytes)
        .expect("the stored mail event decodes")
        .expect("the event belongs to mail");
    assert_eq!(
        decoded.run.as_ref().map(|run| run.0.as_str()),
        Some("run-one")
    );
    assert_eq!(decoded, written);

    let mut state = jojobot_domain::log::mail::State::default();
    state
        .apply_in_run(&MailEvent::MessagePosted(Box::new(posted())), None)
        .expect("the message exists");
    state
        .apply_in_run(
            &decoded.payload,
            decoded.run.as_ref().map(|run| run.0.as_str()),
        )
        .expect("the decoded transition applies");
    let letter = state
        .letter(&MessageId("m1".into()))
        .expect("the message is held");
    assert_eq!(letter.steps.len(), 1);
    assert_eq!(letter.steps[0].session.as_deref(), Some("run-one"));
    assert_eq!(letter.steps[0].from, Some(MessageState::New));
    assert_eq!(letter.steps[0].at, at());
}

#[test]
fn another_familys_kind_is_not_this_familys_and_an_unknown_mail_kind_is_an_error() {
    let other = br#"{"event_kind":"TeachingRecorded","meaning_version":1,"payload":{}}"#;
    assert_eq!(decode_own::<MailEvent>(other), Ok(None));

    let (event, _) = every_kind().remove(0);
    let bytes = encode_own(&envelope(event));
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
        Err(CodecError::Unreadable { .. })
    ));
}

#[test]
fn every_typed_sender_is_kept_through_the_codec_the_index_and_a_snapshot() {
    use jojobot_domain::log::mail::State;

    let (_, golden) = every_kind()
        .into_iter()
        .find(|(event, _)| matches!(event, MailEvent::MessagePosted(_)))
        .unwrap();
    let mut state = State::default();
    let mut senders = Vec::new();
    for (id, sender) in [
        ("m1", serde_json::json!({"App":"springfield-ci"})),
        ("m2", serde_json::json!({"App":"springfield-watch"})),
        ("m3", serde_json::json!({"Object":"obj-beta"})),
        ("m4", serde_json::json!("Jojobot")),
    ] {
        let mut stored: serde_json::Value = serde_json::from_str(golden).unwrap();
        let message = &mut stored["payload"]["MessagePosted"];
        message["message"] = id.into();
        message["thread_root"] = id.into();
        message["sender"] = sender.clone();
        let bytes = serde_json::to_vec(&stored).unwrap();
        let event = decode_own::<MailEvent>(&bytes)
            .expect("a typed sender decodes")
            .unwrap();
        state.apply_in_run(&event.payload, None).unwrap();
        let encoded: serde_json::Value = serde_json::from_slice(&encode_own(&event)).unwrap();
        assert_eq!(encoded["payload"]["MessagePosted"]["sender"], sender);
        let typed: Sender = serde_json::from_value(sender).unwrap();
        senders.push((typed, id));
    }
    let restored: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert_eq!(restored, state);
    for (sender, id) in &senders {
        let found: Vec<_> = restored
            .from([sender])
            .into_iter()
            .map(|letter| letter.posted.message.as_str())
            .collect();
        assert_eq!(found, [*id], "{sender:?}");
    }
}

#[test]
fn session_import_codec_pins_the_completion_marker_and_meaning() {
    use jojobot_domain::log::sessions::SessionEvent;
    let event = Event {
        event_kind: "SessionsSessionsImportCompleted".into(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(at()),
        imported_source_time: None,
        payload: SessionEvent::SessionsImportCompleted,
    };
    let bytes = encode_own(&event);
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["event_kind"], "SessionsSessionsImportCompleted");
    assert_eq!(stored["meaning_version"], 1);
    assert_eq!(decode_own::<SessionEvent>(&bytes).unwrap(), Some(event));
    assert_eq!(decode_own::<MailEvent>(&bytes).unwrap(), None);
    let mut changed = stored.clone();
    changed["meaning_version"] = 2.into();
    assert!(decode_own::<SessionEvent>(&serde_json::to_vec(&changed).unwrap()).is_err());
    changed = stored;
    changed["event_kind"] = "SessionsUnknown".into();
    assert!(decode_own::<SessionEvent>(&serde_json::to_vec(&changed).unwrap()).is_err());
}

/// The events as the build before this one wrote them, in the order of [`every_kind`].
const STORED_BEFORE: [&str; 10] = [
    r#"{"event_kind":"MailMailboxCreated","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxCreated":{"box_id":"box-alpha","name":"alpha","owner":"obj-alpha"}}}"#,
    r#"{"event_kind":"MailMailboxRepointed","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MailboxRepointed":{"box_id":"box-alpha","from_owner":"obj-alpha","to_owner":"obj-gamma","name_after":"gamma"}}}"#,
    r#"{"event_kind":"MailMessagePosted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessagePosted":{"message":"m1","box_id":"box-alpha","sender":{"Object":"obj-beta"},"recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null}}}"#,
    r#"{"event_kind":"MailMessageTransitioned","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageTransitioned":{"message":"m1","from":"new","to":"Read","by_box":"box-alpha","taker":"posting","notes":null,"reason":null,"at":"2023-11-14T22:13:20Z","cause":"Explicit"}}}"#,
    r#"{"event_kind":"MailPushQueued","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushQueued":{"message":"m1","due_at":"2023-11-14T22:13:20Z"}}}"#,
    r#"{"event_kind":"MailPushAttempted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushAttempted":{"message":"m1","attempt":1,"outcome":"Failed","at":"2023-11-14T22:13:20Z","next_due":"2023-11-14T22:13:20Z"}}}"#,
    r#"{"event_kind":"MailPushFinished","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"PushFinished":{"message":"m1","outcome":"Withdrawn","at":"2023-11-14T22:13:20Z"}}}"#,
    r#"{"event_kind":"MailMessageImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"MessageImported":{"posted":{"message":"m1","box_id":"box-alpha","sender":{"Object":"obj-beta"},"recipient":"obj-alpha","subject":"a subject","body":"a body","in_reply_to":null,"thread_root":"m1","supersedes":null,"sent_at":"2023-11-14T22:13:20Z","sender_mail_waiting_at_send":2,"posted_by_session":null},"state":{"Quarantined":{"by":"alpha","reason":"set aside","at":"2023-11-14T22:13:20Z"}},"taken_by":"reading","notes":"a note","history":[{"ordinal":1,"from":"new","to":"Read","by_box":"alpha","notes":null,"reason":null,"session":"run-one","at":"2023-11-14T22:13:20Z"}]}}}"#,
    r#"{"event_kind":"MailUnreadableImported","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":{"UnreadableImported":{"card":"u1","box_id":null,"raw":[{"column":"body","value":null}],"why":"no body"}}}"#,
    r#"{"event_kind":"MailMailImportCompleted","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":"2023-11-14T22:13:20Z","imported_source_time":null,"payload":"MailImportCompleted"}"#,
];

/// **A kind that names another event than its payload is not read.**
#[test]
fn a_kind_that_does_not_match_its_payload_is_not_read() {
    use jojobot_domain::log::claims::ClaimEvent;
    let stored = encode_own(&Event::new(
        "",
        0,
        None,
        ClaimEvent::AddressBound {
            object: ObjectId("k1".into()),
            address: "person:homer".into(),
        },
    ));
    decode(&stored).expect("the control reads");
    let text = String::from_utf8(stored).expect("json is text");
    let forged = text.replace("ClaimsAddressBound", "ClaimsAddressRetired");
    assert_ne!(forged, text, "the kind was replaced");
    let read = decode(forged.as_bytes());
    assert!(matches!(read, Err(CodecError::Unknown(..))), "{read:?}");
}
