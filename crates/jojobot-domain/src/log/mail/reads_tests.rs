//! What the reads answer from the State: order, what a board leaves out, and what a
//! history names.

use super::tests::{TestHandles, at, created, message, moved, post, state_after};
use super::*;
use crate::log::ObjectId;
use crate::mailbox::{MailboxName, MessageEventKind, MessageState};
use crate::memory::EntityId;

fn ids(messages: &[crate::mailbox::Message]) -> Vec<&str> {
    messages.iter().map(|held| held.id.as_str()).collect()
}

#[test]
fn an_imported_history_continues_after_its_highest_stored_ordinal() {
    let prefix = [
        created("alpha"),
        MailEvent::MessageImported(Box::new(Imported {
            posted: super::tests::posted("m1", "alpha", 10),
            state: ImportedState::Read,
            taken_by: Some(crate::mailbox::TakenBy::Reading),
            notes: None,
            history: vec![ImportedStep {
                ordinal: 7,
                from: Some(MessageState::New),
                to: To::Read,
                by_box: Some("alpha".into()),
                notes: None,
                reason: None,
                session: Some("run-one".into()),
                at: at(12),
            }],
        })),
    ];
    let mut state = state_after(&prefix);
    let prepared = prepare_process(
        &state,
        &TestHandles,
        &[message("m1")],
        &MailboxName("alpha".into()),
        Some("done"),
        at(20),
    )
    .expect("the imported read message can be processed");
    for event in &prepared.events {
        state.apply(event).expect("the transition applies");
    }
    let history = message_history(&state, &message("m1")).expect("the history reads");
    assert_eq!(
        history
            .iter()
            .map(|event| event.ordinal)
            .collect::<Vec<_>>(),
        [7, 8]
    );
    assert_eq!(history[0].kind, MessageEventKind::Read);
    assert_eq!(history[1].kind, MessageEventKind::Processed);
    let mut replay = prefix.to_vec();
    replay.extend(prepared.events);
    assert_eq!(State::replay(&replay).expect("replay"), state);
    let snapshot = serde_json::to_vec(&state).expect("snapshot");
    let restored: State = serde_json::from_slice(&snapshot).expect("restored snapshot");
    assert_eq!(message_history(&restored, &message("m1")).unwrap(), history);
}

#[test]
fn equal_time_delivery_keeps_the_filing_order_of_imported_and_live_messages() {
    for imported in [false, true] {
        let mut prefix = vec![created("alpha")];
        for id in ["m9", "m3"] {
            let posted = super::tests::posted(id, "alpha", 10);
            prefix.push(if imported {
                MailEvent::MessageImported(Box::new(Imported {
                    posted,
                    state: ImportedState::New,
                    taken_by: None,
                    notes: None,
                    history: Vec::new(),
                }))
            } else {
                MailEvent::MessagePosted(Box::new(posted))
            });
        }
        let mut state = state_after(&prefix);
        assert_eq!(ids(&scan_messages(&state, &TestHandles)), ["m9", "m3"]);
        let prepared = prepare_read_box(
            &state,
            &TestHandles,
            &MailboxName("alpha".into()),
            crate::mailbox::TakenBy::Reading,
            at(20),
        )
        .expect("the box reads");
        let crate::mailbox::Guarded::Written(delivery) = prepared.answer else {
            panic!("the box exists");
        };
        assert_eq!(
            delivery
                .messages
                .iter()
                .map(|held| held.message.id.as_str())
                .collect::<Vec<_>>(),
            ["m9", "m3"]
        );
        for event in &prepared.events {
            state.apply(event).expect("delivery applies");
        }
        assert_eq!(
            state
                .unprocessed(&super::tests::box_id("alpha"))
                .map(|id| id.as_str())
                .collect::<Vec<_>>(),
            ["m9", "m3"]
        );
        prefix.extend(prepared.events);
        assert_eq!(State::replay(&prefix).expect("replay"), state);
    }
}

#[test]
fn the_boxes_list_in_the_order_they_were_opened_with_their_counts_and_set_aside_cards() {
    let state = state_after(&[
        created("beta"),
        created("alpha"),
        post("m1", "alpha", 10),
        post("m2", "alpha", 11),
        moved("m2", MessageState::New, To::Quarantined, 12),
    ]);
    let listed = list_mailboxes(&state, &TestHandles);
    let names: Vec<&str> = listed.iter().map(|held| held.name.as_str()).collect();
    assert_eq!(names, ["beta", "alpha"], "opening order, not name order");
    let alpha = &listed[1];
    assert_eq!((alpha.counts.new, alpha.counts.read), (1, 0));
    assert_eq!(
        alpha
            .quarantined
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>(),
        ["m2"],
        "a set-aside message is counted apart, not in the states"
    );
}

#[test]
fn the_board_lists_oldest_first_by_the_declared_instant_with_the_filing_order_breaking_a_tie() {
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 30),
        post("m2", "alpha", 10),
        post("m3", "alpha", 10),
        post("m4", "alpha", 20),
        moved("m4", MessageState::New, To::Quarantined, 40),
    ]);
    let board = scan_messages(&state, &TestHandles);
    assert_eq!(
        ids(&board),
        ["m2", "m3", "m1"],
        "m2 and m3 share an instant and keep the order they were filed in; the set-aside m4 is not listed"
    );
    assert!(message_by_id(&state, &TestHandles, &message("m4")).is_none());
    assert_eq!(
        message_by_id(&state, &TestHandles, &message("m1")).map(|held| held.mailbox),
        Some(MailboxName("alpha".into()))
    );
}

#[test]
fn a_replaced_message_is_on_the_board_as_superseded_and_by_id_and_by_sender_reads_the_board() {
    let mut replacement = super::tests::posted("m2", "alpha", 20);
    replacement.supersedes = Some(message("m1"));
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        MailEvent::MessagePosted(Box::new(replacement)),
    ]);
    let board = scan_messages(&state, &TestHandles);
    assert_eq!(ids(&board), ["m1", "m2"]);
    assert_eq!(board[0].state, MessageState::Superseded);
    assert_eq!(board[0].superseded_by, Some(message("m2")));
    assert_eq!(
        ids(&messages_by_id(
            &state,
            &TestHandles,
            &[message("m2"), message("zz9")]
        )),
        ["m2"],
        "an id the State does not hold is not found"
    );
    assert_eq!(
        ids(&sent_by(&state, &TestHandles, &["bot:beta"])),
        ["m1", "m2"]
    );
    assert!(
        sent_by(&state, &TestHandles, &[]).is_empty(),
        "nobody asked for is nobody found"
    );
    assert!(sent_by(&state, &TestHandles, &["bot:nobody"]).is_empty());
}

#[test]
fn a_history_names_each_change_with_its_prior_state_box_notes_reason_and_run() {
    let mut state = state_after(&[created("alpha"), post("m1", "alpha", 10)]);
    state
        .apply_in_run(
            &moved("m1", MessageState::New, To::Read, 20),
            Some("run-one"),
            crate::log::Position(0),
        )
        .expect("applies");
    state
        .apply_in_run(
            &moved("m1", MessageState::Read, To::Processed, 30),
            None,
            crate::log::Position(0),
        )
        .expect("applies");
    let history = message_history(&state, &message("m1")).expect("a message");
    assert_eq!(history.len(), 2);
    assert_eq!(
        (
            history[0].ordinal,
            history[0].kind,
            history[0].prior_state,
            history[0].by_session.as_deref(),
            history[0].by_box.as_ref().map(|name| name.as_str()),
            history[0].at,
        ),
        (
            1,
            MessageEventKind::Read,
            MessageState::New,
            Some("run-one"),
            Some("alpha"),
            at(20)
        )
    );
    assert_eq!(
        (
            history[1].kind,
            history[1].prior_state,
            history[1].notes.as_deref()
        ),
        (
            MessageEventKind::Processed,
            MessageState::Read,
            Some("done")
        )
    );
    assert_eq!(history[1].by_session, None, "a change no run was known for");
    assert!(matches!(
        message_history(&state, &message("zz9")),
        Err(crate::mailbox::MailboxError::UnknownMessage { .. })
    ));
}

#[test]
fn the_history_of_a_set_aside_message_reads() {
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        post("m2", "alpha", 11),
        post("m3", "alpha", 12),
        moved("m3", MessageState::New, To::Quarantined, 20),
        moved("m1", MessageState::New, To::Read, 21),
    ]);
    let aside = message_history(&state, &message("m3")).expect("a set-aside message has one");
    assert_eq!(aside[0].kind, MessageEventKind::Quarantined);
    assert_eq!(aside[0].reason.as_deref(), Some("set aside"));
}

/// Counts the senders it names: a message is rendered once per name it asks for,
/// so the count is the number of messages a read rendered.
struct Counting(std::sync::atomic::AtomicUsize);

impl Handles for Counting {
    fn handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        TestHandles.handle_of(id)
    }

    fn own_handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        self.handle_of(id)
    }

    fn id_of(&self, handle: &str) -> Option<ObjectId> {
        TestHandles.id_of(handle)
    }
}

impl Counting {
    fn rendered(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn a_board_of_fifty() -> State {
    let mut events = vec![created("alpha")];
    events.extend((0..50).map(|n| post(&format!("m{n}"), "alpha", n)));
    let mut gamma = super::tests::posted("g1", "alpha", 60);
    gamma.sender = Sender::Object(super::tests::obj("bot:gamma"));
    events.push(MailEvent::MessagePosted(Box::new(gamma)));
    state_after(&events)
}

#[test]
fn asking_for_two_ids_on_a_board_of_fifty_renders_two_messages() {
    let state = a_board_of_fifty();
    let names = Counting(Default::default());
    let found = messages_by_id(&state, &names, &[message("m40"), message("m3")]);
    assert_eq!(ids(&found), ["m3", "m40"], "board order, only those two");
    assert_eq!(names.rendered(), 2, "the whole board was rendered");
}

#[test]
fn a_sender_of_one_message_renders_one_message() {
    let state = a_board_of_fifty();
    let names = Counting(Default::default());
    let found = sent_by(&state, &names, &["bot:gamma"]);
    assert_eq!(ids(&found), ["g1"]);
    assert_eq!(names.rendered(), 1, "the whole board was rendered");
}

#[test]
fn a_read_of_one_box_renders_only_that_box() {
    let state = two_boxes();
    let names = Counting(Default::default());
    let only = MailboxName("beta".into());
    let (found, left_out) = select_messages(&state, &names, Some(&only), None, |_, _| true);
    assert_eq!(ids(&found), ["b1"]);
    assert_eq!(left_out, 0);
    assert_eq!(names.rendered(), 1, "the whole board was rendered");
}

#[test]
fn a_scoped_read_renders_only_what_the_reader_keeps() {
    let state = two_boxes();
    let names = Counting(Default::default());
    let (found, left_out) =
        select_messages(&state, &names, None, Some("bot:gamma"), |held, authored| {
            held.as_str() == "beta" || authored
        });
    assert_eq!(
        ids(&found),
        ["b1", "g1"],
        "one by its box, one by its author"
    );
    assert_eq!(left_out, 50);
    assert_eq!(names.rendered(), 2, "the whole board was rendered");
}

fn two_boxes() -> State {
    let mut events = vec![created("alpha"), created("beta"), post("b1", "beta", 55)];
    events.extend((0..50).map(|n| post(&format!("m{n}"), "alpha", n)));
    let mut gamma = super::tests::posted("g1", "alpha", 60);
    gamma.sender = Sender::Object(super::tests::obj("bot:gamma"));
    events.push(MailEvent::MessagePosted(Box::new(gamma)));
    state_after(&events)
}

#[test]
fn the_same_ids_in_any_order_read_as_the_board_narrowed_to_them() {
    // Filed out of the order of their declared instants, with one tie.
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 30),
        post("m2", "alpha", 10),
        post("m3", "alpha", 20),
        post("m4", "alpha", 10),
        post("m5", "alpha", 5),
        moved("m3", MessageState::New, To::Quarantined, 40),
    ]);
    let wanted = ["m1", "m2", "m3", "m4"];
    let board = scan_messages(&state, &TestHandles);
    let narrowed: Vec<_> = ids(&board)
        .into_iter()
        .filter(|id| wanted.contains(id))
        .collect();
    assert_eq!(narrowed, ["m2", "m4", "m1"]);
    for asked in [
        ["m1", "m2", "m3", "m4", "zz9"],
        ["zz9", "m4", "m3", "m2", "m1"],
        ["m4", "m1", "m4", "m3", "m2"],
    ] {
        let asked = asked.map(message);
        assert_eq!(ids(&messages_by_id(&state, &TestHandles, &asked)), narrowed);
    }
}

#[test]
fn the_states_by_id_are_those_of_the_messages_by_id() {
    let mut replacement = super::tests::posted("m3", "alpha", 30);
    replacement.supersedes = Some(message("m1"));
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 10),
        post("m2", "alpha", 20),
        MailEvent::MessagePosted(Box::new(replacement)),
        moved("m2", MessageState::New, To::Quarantined, 40),
    ]);
    let asked = ["m1", "m2", "m3", "zz9"].map(message);
    let states: Vec<_> = messages_by_id(&state, &TestHandles, &asked)
        .into_iter()
        .map(|found| (found.id, found.state))
        .collect();
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].1, MessageState::Superseded);
    assert_eq!(states_by_id(&state, &asked), states);
}

#[test]
fn a_sender_listing_is_the_senders_messages_as_ids_and_boxes() {
    let state = state_after(&[
        created("alpha"),
        post("m1", "alpha", 30),
        post("m2", "alpha", 10),
        post("m3", "alpha", 10),
        moved("m2", MessageState::New, To::Quarantined, 40),
    ]);
    let built: Vec<_> = sent_by(&state, &TestHandles, &["bot:beta"])
        .into_iter()
        .map(|found| (found.id, found.mailbox))
        .collect();
    assert_eq!(built.len(), 2);
    assert_eq!(
        sent_listing(&state, &TestHandles, "bot:beta"),
        ("bot:beta".to_string(), built)
    );
}
