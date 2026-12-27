//! "What do I still owe?"
//!
//! Mail a read handed over stays owed until it is closed. A later read counts
//! it and does not ship it again, and a post says only how much there is. A
//! read of a box with nothing in it says what it looked through.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn post_note(from: &Session, number: usize) -> String {
    from.post("gamma", &format!("Note {number}"), "The kiln log.")
        .await
}

async fn box_of(reader: &Session, args: Value) -> Value {
    reader.call("read_mailbox", args).await.json()
}

#[tokio::test]
async fn a_pile_of_read_mail_is_counted_and_names_its_five_oldest() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;

    // A box that never held anything says what was looked through.
    let empty = box_of(&gamma, json!({})).await;
    assert!(
        empty["searched"]
            .as_str()
            .is_some_and(|searched| searched.contains("gamma") && searched.contains("(0)")),
        "{empty}"
    );
    assert!(empty.get("leftovers").is_none(), "{empty}");

    let mut sent = Vec::new();
    for number in 1..=5 {
        sent.push(post_note(&otto, number).await);
    }
    gamma.drain().await;

    // Five read messages are all named, and nothing is left out of the ids.
    let five = box_of(&gamma, json!({})).await;
    assert_eq!(five["leftovers"]["count"], 5, "{five}");
    assert_eq!(five["leftovers"]["ids"], json!(sent), "{five}");
    assert!(five["leftovers"].get("ids_left_out").is_none(), "{five}");
    assert!(five.get("searched").is_none(), "mail is owed: {five}");

    for number in 6..=7 {
        sent.push(post_note(&otto, number).await);
    }
    gamma.drain().await;

    // Seven: the five oldest by name and the rest by count.
    let seven = box_of(&gamma, json!({})).await;
    assert_eq!(seven["leftovers"]["count"], 7, "{seven}");
    assert_eq!(seven["leftovers"]["ids"], json!(sent[..5]), "{seven}");
    assert_eq!(seven["leftovers"]["ids_left_out"], 2, "{seven}");

    // A poll counts them and takes nothing.
    let polled = box_of(&gamma, json!({"counts_only": true})).await;
    assert_eq!(polled["delivered"], false, "{polled}");
    assert_eq!(polled["leftovers"]["count"], 7, "{polled}");
    assert!(polled["leftovers"].get("ids").is_none(), "{polled}");

    // A post says how much is owed and carries no envelope for it.
    let posted = gamma
        .call("post_message", json!({"to": "otto", "body": "Seen."}))
        .await
        .json();
    assert_eq!(posted["your_mail"]["leftovers"]["count"], 7, "{posted}");
    assert!(
        posted["your_mail"]["leftovers"].get("ids").is_none(),
        "{posted}"
    );
    for envelope in ["messages", "mailbox", "new_only"] {
        assert!(posted["your_mail"].get(envelope).is_none(), "{posted}");
    }

    // Closed, the mail is owed by nobody and the empty read counts it.
    gamma
        .call("mark_processed", json!({"message_ids": sent}))
        .await;
    let done = box_of(&gamma, json!({})).await;
    assert!(done.get("leftovers").is_none(), "{done}");
    assert!(
        done["searched"]
            .as_str()
            .is_some_and(|searched| searched.contains("(7)")),
        "{done}"
    );
    let quiet = gamma
        .call("post_message", json!({"to": "otto", "body": "All closed."}))
        .await
        .json();
    assert!(quiet.get("your_mail").is_none(), "{quiet}");

    otto.wrap("sent the kiln log").await;
}

/// A note to yourself waits in your own box for a later read.
#[tokio::test]
async fn a_post_into_your_own_box_hands_nothing_back() {
    let (_story, otto) = Story::begin_with_session("bot:otto").await;

    let sent = otto
        .call(
            "post_message",
            json!({"to": "otto", "body": "Look at the flue."}),
        )
        .await
        .json();
    assert_eq!(sent["sender_mail_waiting_at_send"], 0, "{sent}");
    assert!(sent.get("your_mail").is_none(), "{sent}");

    let polled = box_of(&otto, json!({"counts_only": true})).await;
    assert_eq!(polled["counts"]["new"], 1, "{polled}");
    let delivered = box_of(&otto, json!({})).await;
    assert_eq!(delivered["messages"][0]["id"], sent["id"], "{delivered}");
    assert_eq!(
        delivered["messages"][0]["sender_mail_waiting_at_send"], 0,
        "nothing was waiting when it was sent: {delivered}"
    );

    otto.wrap("left a note").await;
}

/// The sender of a replacement is told apart from a new subject: the reader is
/// told which message they already finished.
#[tokio::test]
async fn a_replacement_of_a_finished_message_says_it_was_processed() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;

    let first = otto.post("gamma", "Room", "Room four.").await;
    gamma.drain().await;
    gamma.processed(&first, "noted").await;
    otto.call(
        "post_message",
        json!({"to": "gamma", "body": "Room nine.", "supersedes": &first}),
    )
    .await;

    let delivered = box_of(&gamma, json!({})).await;
    let seen = &delivered["messages"][0]["already_seen"];
    assert_eq!(seen["id"], first.as_str(), "{delivered}");
    assert_eq!(seen["state"], "processed", "{delivered}");

    otto.wrap("moved the meeting").await;
}

/// A reader can tell mail a run left and finished from mail a run still works
/// on.
#[tokio::test]
async fn mail_from_another_run_says_whether_that_run_has_ended() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let sent = otto.post("gamma", "Room", "Room four.").await;
    let gamma = story.as_bot("bot:gamma").await;

    let working = gamma
        .call("read_message", json!({"message_id": &sent}))
        .await
        .json();
    assert_eq!(working["written_by_other_run"]["ended"], false, "{working}");

    otto.wrap("left the room number").await;
    let after = gamma
        .call("read_message", json!({"message_id": &sent}))
        .await
        .json();
    assert_eq!(after["written_by_other_run"]["ended"], true, "{after}");
}

/// The first post to the operator teaches how to quote them, once in a run.
#[tokio::test]
async fn the_first_post_to_the_operator_teaches_quoting_once() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:lisa", "Lisa").await;
    otto.event_with(
        "topic:instance",
        "who the operator is",
        json!({"operator": "person:lisa"}),
        &[],
    )
    .await;
    otto.add("bot:gamma", "Gamma").await;
    story.permit_operator_posts("bot:otto").await;

    let to_a_bot = otto
        .call("post_message", json!({"to": "gamma", "body": "Room four."}))
        .await
        .json();
    assert!(to_a_bot.get("teaching").is_none(), "{to_a_bot}");

    let first = otto
        .call(
            "post_message",
            json!({"to": "person:lisa", "body": "The room is booked."}),
        )
        .await
        .json();
    assert!(
        first["teaching"].to_string().contains("@kind:slug#fN"),
        "{first}"
    );
    let second = otto
        .call(
            "post_message",
            json!({"to": "person:lisa", "body": "It is room four."}),
        )
        .await
        .json();
    assert!(second.get("teaching").is_none(), "{second}");

    otto.wrap("told the operator about the room").await;
}
