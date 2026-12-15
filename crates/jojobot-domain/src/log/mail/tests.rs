//! What the mail events say: counts, order, replacement, push and the wire names.

use jiff::Timestamp;

use super::*;
use crate::log::ObjectId;
use crate::mailbox::{MailboxName, MessageId, MessageState, TakenBy};
use crate::memory::EntityId;

pub(super) fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_700_000_000 + second).expect("a moment")
}

/// The permanent id a test gives the object a handle names. It shares nothing with the
/// handle's spelling, so a read that shows the id where a handle belongs is visible.
pub(super) fn obj(handle: &str) -> ObjectId {
    ObjectId(format!("obj-{}", handle.replace(':', "-")))
}

pub(super) fn party(handle: &str) -> Party {
    Party {
        id: obj(handle),
        handle: EntityId(handle.to_string()),
    }
}

/// Resolves the objects the tests name: `bot:` and `person:` handles over the ids [`obj`] makes.
pub(super) struct TestHandles;

impl Handles for TestHandles {
    fn handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        let rest = id.0.strip_prefix("obj-")?;
        let (kind, slug) = rest.split_once('-')?;
        Some(EntityId(format!("{kind}:{slug}")))
    }

    fn own_handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        self.handle_of(id)
    }

    fn id_of(&self, handle: &str) -> Option<ObjectId> {
        handle.contains(':').then(|| obj(handle))
    }
}

pub(super) fn box_id(name: &str) -> BoxId {
    BoxId(format!("box-{name}"))
}

pub(super) fn message(id: &str) -> MessageId {
    MessageId(id.to_string())
}

fn cell(column: &str, value: Option<&str>) -> RawCell {
    RawCell {
        column: column.to_string(),
        value: value.map(str::to_string),
    }
}

pub(super) fn created(name: &str) -> MailEvent {
    MailEvent::MailboxCreated {
        box_id: box_id(name),
        name: MailboxName(name.to_string()),
        owner: obj(&format!("bot:{name}")),
    }
}

pub(super) fn posted(id: &str, to: &str, second: i64) -> Posted {
    Posted {
        message: message(id),
        box_id: box_id(to),
        sender: Sender::Object(obj("bot:beta")),
        recipient: obj(&format!("bot:{to}")),
        subject: None,
        body: format!("body of {id}"),
        in_reply_to: None,
        thread_root: message(id),
        supersedes: None,
        sent_at: at(second),
        sender_mail_waiting_at_send: Some(0),
        posted_by_session: None,
    }
}

pub(super) fn post(id: &str, to: &str, second: i64) -> MailEvent {
    MailEvent::MessagePosted(Box::new(posted(id, to, second)))
}

pub(super) fn moved(id: &str, from: MessageState, to: To, second: i64) -> MailEvent {
    MailEvent::MessageTransitioned(Transition {
        message: message(id),
        from,
        to,
        by_box: Some(box_id("alpha")),
        taker: (to == To::Read).then_some(TakenBy::Reading),
        notes: (to == To::Processed).then(|| "done".to_string()),
        reason: (to == To::Quarantined).then(|| "set aside".to_string()),
        at: at(second),
        cause: Cause::Explicit,
    })
}

pub(super) fn state_after(events: &[MailEvent]) -> State {
    // A real boot declares the kinds before mail reads its owners.
    crate::memory::kinds::intern_declared(crate::memory::kinds::SHIPPED);
    State::replay(events).expect("the events apply")
}

pub(super) fn counts(state: &State, name: &str) -> Counts {
    state.counts(&box_id(name)).expect("the box is held")
}

#[test]
fn a_post_counts_new_and_a_box_delivers_oldest_first_by_the_declared_instant() {
    let state = state_after(&[
        created("alpha"),
        post("m2", "alpha", 20),
        post("m1", "alpha", 10),
    ]);
    assert_eq!(counts(&state, "alpha").new, 2);
    let order: Vec<&str> = state
        .unprocessed(&box_id("alpha"))
        .map(|id| id.as_str())
        .collect();
    assert_eq!(
        order,
        ["m1", "m2"],
        "by the declared instant, not by arrival"
    );
    assert_eq!(state.oldest_new(&box_id("alpha")), Some(at(10)));
    // Filing order breaks a tie between two messages declared at one instant.
    let tied = state_after(&[
        created("alpha"),
        post("m9", "alpha", 5),
        post("m3", "alpha", 5),
    ]);
    let order: Vec<&str> = tied
        .unprocessed(&box_id("alpha"))
        .map(|id| id.as_str())
        .collect();
    assert_eq!(order, ["m9", "m3"]);
    assert_eq!(state.served_state(&message("m1")), Some(MessageState::New));
}

#[test]
fn taking_delivery_and_processing_move_the_counts_and_keep_the_history() {
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        post("m2", "alpha", 11),
        moved("m1", MessageState::New, To::Read, 30),
        moved("m1", MessageState::Read, To::Processed, 40),
    ]);
    let held = counts(&state, "alpha");
    assert_eq!((held.new, held.read, held.processed), (1, 0, 1));
    assert_eq!(state.taken_by(&message("m1")), Some(TakenBy::Reading));
    assert_eq!(state.notes(&message("m1")), Some("done"));
    let steps: Vec<To> = state
        .history(&message("m1"))
        .iter()
        .map(|step| step.to)
        .collect();
    assert_eq!(steps, [To::Read, To::Processed]);
    assert_eq!(state.oldest_new(&box_id("alpha")), Some(at(11)));
    let owed: Vec<&str> = state
        .unprocessed(&box_id("alpha"))
        .map(|id| id.as_str())
        .collect();
    assert_eq!(owed, ["m2"], "a processed message is owed no more");
}

#[test]
fn mail_activity_advances_the_stated_clock_without_wall_clock_pushes() {
    let day = at(0).to_zoned(jiff::tz::TimeZone::UTC).date();
    let mut state = state_after(&[created("alpha"), post("m1", "alpha", 10)]);
    assert_eq!(state.newest_stamp_from(day), Some(at(10)));
    state
        .apply(&MailEvent::PushQueued {
            message: message("m1"),
            due_at: at(90_000),
        })
        .unwrap();
    for (sent, second) in [(false, 90_001), (true, 90_061)] {
        let prepared = prepare_push_result(
            &state,
            &message("m1"),
            sent,
            at(second),
            &crate::push::Policy::default(),
        )
        .expect("the push result has a pending intent");
        for event in prepared.events {
            state.apply(&event).expect("the emitted push event applies");
        }
    }
    assert_eq!(state.newest_stamp_from(day), Some(at(10)));
    assert_eq!(state.newest_stamp_from(day.tomorrow().unwrap()), None);
    state
        .apply(&moved("m1", MessageState::New, To::Quarantined, 20))
        .unwrap();
    assert_eq!(state.newest_stamp_from(day), Some(at(20)));
    let snapshot = serde_json::to_vec(&state).unwrap();
    let restored: State = serde_json::from_slice(&snapshot).unwrap();
    assert_eq!(restored.newest_stamp_from(day), Some(at(20)));
}

#[test]
fn a_replacement_supersedes_its_unread_original_and_setting_it_aside_gives_it_back() {
    let mut replacement = posted("m2", "alpha", 20);
    replacement.supersedes = Some(message("m1"));
    let mut state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        MailEvent::MessagePosted(Box::new(replacement)),
    ]);
    let held = counts(&state, "alpha");
    assert_eq!((held.new, held.superseded), (1, 1));
    assert_eq!(
        state.served_state(&message("m1")),
        Some(MessageState::Superseded)
    );
    assert_eq!(state.replaced_by(&message("m1")), Some(&message("m2")));
    let owed: Vec<&str> = state
        .unprocessed(&box_id("alpha"))
        .map(|id| id.as_str())
        .collect();
    assert_eq!(owed, ["m2"], "a replaced message is never delivered");

    state
        .apply(&moved("m2", MessageState::New, To::Quarantined, 50))
        .expect("the replacement is set aside");
    let held = counts(&state, "alpha");
    assert_eq!(
        (held.new, held.superseded, held.quarantined),
        (1, 0, 1),
        "the original is given back"
    );
    assert_eq!(state.replaced_by(&message("m1")), None);
    assert_eq!(state.served_state(&message("m2")), None);
    let owed: Vec<&str> = state
        .unprocessed(&box_id("alpha"))
        .map(|id| id.as_str())
        .collect();
    assert_eq!(owed, ["m1"]);
    assert_eq!(
        state
            .set_aside_in(&box_id("alpha"))
            .map(|id| id.as_str())
            .collect::<Vec<_>>(),
        ["m2"]
    );
}

#[test]
fn a_replacement_does_not_supersede_an_original_that_was_already_read() {
    let mut replacement = posted("m2", "alpha", 20);
    replacement.supersedes = Some(message("m1"));
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        moved("m1", MessageState::New, To::Read, 15),
        MailEvent::MessagePosted(Box::new(replacement)),
    ]);
    let held = counts(&state, "alpha");
    assert_eq!((held.new, held.read, held.superseded), (1, 1, 0));
}

#[test]
fn a_repoint_moves_the_name_and_owner_and_leaves_the_messages_in_the_box() {
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        MailEvent::MailboxRepointed {
            box_id: box_id("alpha"),
            from_owner: obj("bot:alpha"),
            to_owner: obj("bot:gamma"),
            name_after: MailboxName("gamma".into()),
        },
    ]);
    assert_eq!(state.box_named(&MailboxName("alpha".into())), None);
    assert_eq!(
        state.box_named(&MailboxName("gamma".into())),
        Some(&box_id("alpha"))
    );
    let (name, owner) = state.box_of(&box_id("alpha")).expect("the box");
    assert_eq!((name.as_str(), owner), ("gamma", &obj("bot:gamma")));
    assert_eq!(counts(&state, "alpha").new, 1);
}

#[test]
fn a_push_is_due_until_it_is_attempted_and_finished() {
    let mut state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        MailEvent::PushQueued {
            message: message("m1"),
            due_at: at(10),
        },
    ]);
    let due = |state: &State, now: i64| -> Vec<String> {
        state
            .due_pushes(at(now))
            .map(|(_, id)| id.to_string())
            .collect()
    };
    assert_eq!(due(&state, 9), Vec::<String>::new());
    assert_eq!(due(&state, 10), ["m1"]);
    state
        .apply(&MailEvent::PushAttempted {
            message: message("m1"),
            attempt: 1,
            outcome: PushOutcome::Failed,
            at: at(11),
            next_due: Some(at(70)),
        })
        .expect("an attempt applies");
    assert_eq!(due(&state, 60), Vec::<String>::new());
    assert_eq!(due(&state, 70), ["m1"]);
    assert_eq!(state.push_of(&message("m1")).expect("a row").attempts, 1);
    state
        .apply(&MailEvent::PushFinished {
            message: message("m1"),
            outcome: PushEnd::Sent,
            at: at(71),
        })
        .expect("the push ends");
    assert_eq!(due(&state, 1_000), Vec::<String>::new());
    assert!(
        state
            .push_of(&message("m1"))
            .expect("a row")
            .ended
            .is_some()
    );
}

#[test]
fn an_imported_message_keeps_its_row_and_history_and_the_import_marks_itself_complete() {
    let stored_step = ImportedStep {
        ordinal: 7,
        from: Some(MessageState::New),
        to: To::Read,
        by_box: Some("alpha".to_string()),
        notes: Some("looked".to_string()),
        reason: None,
        session: Some("run-one".to_string()),
        at: at(12),
    };
    let mut read = posted("m1", "alpha", 10);
    read.in_reply_to = None;
    let mut aside = posted("m2", "alpha", 11);
    aside.supersedes = None;
    let state = state_after(&[
        created("alpha"),
        MailEvent::MessageImported(Box::new(Imported {
            posted: read,
            state: ImportedState::Read,
            taken_by: Some(TakenBy::Posting),
            notes: None,
            history: vec![stored_step],
        })),
        MailEvent::MessageImported(Box::new(Imported {
            posted: aside,
            state: ImportedState::Quarantined {
                by: "bot:alpha".into(),
                reason: "set aside".into(),
                at: Some(at(13)),
            },
            taken_by: None,
            notes: None,
            history: Vec::new(),
        })),
    ]);
    let held = counts(&state, "alpha");
    assert_eq!((held.read, held.quarantined), (1, 1));
    assert_eq!(state.taken_by(&message("m1")), Some(TakenBy::Posting));
    assert_eq!(
        state.history(&message("m1")),
        [Step {
            ordinal: 7,
            position: crate::log::Position(0),
            from: Some(MessageState::New),
            to: To::Read,
            by_box: Some("alpha".to_string()),
            notes: Some("looked".to_string()),
            reason: None,
            session: Some("run-one".to_string()),
            at: at(12),
        }],
        "an imported step keeps every value it was stored with"
    );
    let aside = state.set_aside(&message("m2")).expect("set aside");
    assert_eq!(
        (aside.by.as_str(), aside.reason.as_str(), aside.at),
        ("bot:alpha", "set aside", Some(at(13)))
    );
    assert!(!state.import_completed());
    let mut state = state;
    state
        .apply(&MailEvent::MailImportCompleted)
        .expect("applies");
    assert!(state.import_completed());
}

#[test]
fn an_event_that_names_what_the_state_does_not_hold_is_refused() {
    let mut state = state_after(&[created("alpha"), post("m1", "alpha", 10)]);
    assert!(matches!(
        state.apply(&post("m9", "beta", 12)),
        Err(ApplyError::UnknownBox(_))
    ));
    assert!(matches!(
        state.apply(&moved("m9", MessageState::New, To::Read, 12)),
        Err(ApplyError::UnknownMessage(_))
    ));
    assert!(matches!(
        state.apply(&moved("m1", MessageState::Read, To::Processed, 12)),
        Err(ApplyError::WrongState { .. })
    ));
    assert!(matches!(
        state.apply(&post("m1", "alpha", 12)),
        Err(ApplyError::MessageHeld(_))
    ));
    assert!(matches!(
        state.apply(&created("alpha")),
        Err(ApplyError::BoxHeld(_))
    ));
}

#[test]
fn a_state_reads_back_from_its_serialized_form() {
    let mut replacement = posted("m2", "alpha", 20);
    replacement.supersedes = Some(message("m1"));
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        MailEvent::MessagePosted(Box::new(replacement)),
        MailEvent::PushQueued {
            message: message("m2"),
            due_at: at(20),
        },
        moved("m2", MessageState::New, To::Read, 30),
    ]);
    let bytes = serde_json::to_vec(&state).expect("the State serializes");
    let back: State = serde_json::from_slice(&bytes).expect("the State reads back");
    assert_eq!(back, state);
}

/// **The wire names are stored and nothing outside this process declares them**, so one
/// case pins the literals: the kind of every variant, and the shape of one event.
#[test]
fn the_event_kinds_and_one_wire_shape_are_pinned_by_literal() {
    let every = [
        (created("alpha"), "MailboxCreated"),
        (
            MailEvent::MailboxRepointed {
                box_id: box_id("alpha"),
                from_owner: obj("bot:alpha"),
                to_owner: obj("bot:gamma"),
                name_after: MailboxName("gamma".into()),
            },
            "MailboxRepointed",
        ),
        (post("m1", "alpha", 1), "MessagePosted"),
        (
            moved("m1", MessageState::New, To::Read, 2),
            "MessageTransitioned",
        ),
        (
            MailEvent::PushQueued {
                message: message("m1"),
                due_at: at(1),
            },
            "PushQueued",
        ),
        (
            MailEvent::PushAttempted {
                message: message("m1"),
                attempt: 1,
                outcome: PushOutcome::Sent,
                at: at(2),
                next_due: None,
            },
            "PushAttempted",
        ),
        (
            MailEvent::PushFinished {
                message: message("m1"),
                outcome: PushEnd::Withdrawn,
                at: at(3),
            },
            "PushFinished",
        ),
        (
            MailEvent::MessageImported(Box::new(Imported {
                posted: posted("m1", "alpha", 1),
                state: ImportedState::New,
                taken_by: None,
                notes: None,
                history: Vec::new(),
            })),
            "MessageImported",
        ),
        (
            MailEvent::UnreadableImported(Box::new(Unreadable {
                card: message("m1"),
                box_id: Some(box_id("alpha")),
                raw: vec![cell("body", Some("a row"))],
                why: "no body".into(),
            })),
            "UnreadableImported",
        ),
        (MailEvent::MailImportCompleted, "MailImportCompleted"),
    ];
    for (event, kind) in &every {
        assert_eq!(event.kind(), *kind);
        let wire = serde_json::to_value(event).expect("an event serializes");
        let named = match &wire {
            serde_json::Value::Object(map) => map.keys().next().cloned(),
            serde_json::Value::String(text) => Some(text.clone()),
            other => panic!("an event is a tagged variant, not {other}"),
        };
        assert_eq!(named.as_deref(), Some(*kind), "serde writes the kind");
        let back: MailEvent = serde_json::from_value(wire).expect("an event reads back");
        assert_eq!(&back, event);
    }
    assert_eq!(
        serde_json::to_string(&created("alpha")).expect("serializes"),
        r#"{"MailboxCreated":{"box_id":"box-alpha","name":"alpha","owner":"obj-bot-alpha"}}"#
    );
}

#[test]
fn an_unreadable_row_is_kept_whole_and_counted_in_its_box_and_never_dropped() {
    let card = |id: &str, box_id: Option<BoxId>| {
        MailEvent::UnreadableImported(Box::new(Unreadable {
            card: message(id),
            box_id,
            raw: vec![cell("id", Some(id)), cell("body", None)],
            why: "the description does not parse".into(),
        }))
    };
    let mut state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        card("u1", Some(box_id("alpha"))),
        card("u2", None),
    ]);
    assert_eq!(counts(&state, "alpha").unreadable, 1);
    assert_eq!(
        counts(&state, "alpha").new,
        1,
        "a readable message is unaffected"
    );
    let kept: Vec<&[RawCell]> = state
        .unreadable_in(&box_id("alpha"))
        .map(|held| held.raw.as_slice())
        .collect();
    assert_eq!(
        kept,
        [&[cell("id", Some("u1")), cell("body", None)][..]],
        "every cell is kept, a null apart from an empty text"
    );
    assert_eq!(
        state.unreadable().count(),
        2,
        "a row with no box is kept too"
    );
    // It is no message: it is not delivered and no verb reaches it as one.
    assert_eq!(state.posted(&message("u1")), None);
    assert!(
        state
            .unprocessed(&box_id("alpha"))
            .all(|id| id.as_str() == "m1")
    );
    // A card id is held once, among readable messages and unreadable rows alike.
    assert!(matches!(
        state.apply(&card("u1", None)),
        Err(ApplyError::MessageHeld(_))
    ));
    assert!(matches!(
        state.apply(&card("m1", None)),
        Err(ApplyError::MessageHeld(_))
    ));
    assert!(matches!(
        state.apply(&card("u3", Some(box_id("beta")))),
        Err(ApplyError::UnknownBox(_))
    ));
    let bytes = serde_json::to_vec(&state).expect("serializes");
    let back: State = serde_json::from_slice(&bytes).expect("reads back");
    assert_eq!(back, state);
}

/// A snapshot holds a copy while it encodes, so a post that lands then pays for what the copy
/// does not share.
#[test]
fn a_copy_changed_by_one_post_shares_the_messages_it_did_not_change() {
    let held = 500;
    let mut events = vec![created("alpha")];
    events.extend((0..held).map(|n| post(&format!("m{n}"), "alpha", n)));
    let state = state_after(&events);
    let mut changed = state.clone();
    changed
        .apply(&post("later", "alpha", held))
        .expect("the post applies");
    assert_eq!(changed.messages.len(), state.messages.len() + 1);
    let copied = (state.messages.iter())
        .filter(|(id, row)| !std::ptr::eq(*row, &changed.messages[*id]))
        .count();
    assert!(
        copied * 4 < state.messages.len(),
        "one post copied {copied}"
    );
}
