//! What the reads answer from the State: order, what a board leaves out, and what a
//! history names.

use super::tests::{TestHandles, at, created, message, moved, post, state_after};
use super::*;
use crate::mailbox::{MailboxName, MessageEventKind, MessageState};

fn ids(messages: &[crate::mailbox::Message]) -> Vec<&str> {
    messages.iter().map(|held| held.id.as_str()).collect()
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
        )
        .expect("applies");
    state
        .apply_in_run(&moved("m1", MessageState::Read, To::Processed, 30), None)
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
fn the_history_of_a_set_aside_message_reads_and_the_scan_names_only_messages_with_one() {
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
    let scanned = scan_message_events(&state);
    let named: Vec<&str> = scanned.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        named,
        ["m1", "m3"],
        "m2 has no history, and the ids are in order"
    );
}
