//! "That did not go through. Is anything half sent?"
//!
//! A post or a replacement that is refused names why, and writes nothing: the
//! reader's box holds what it held, and so does the sender's outbox. A reply
//! closes mail in the poster's own box only, and a newer word on a thread
//! closes only that sender's own read messages.
//!
//! **Every refusal is paired with the same call that lands**, and every message
//! that stays open sits beside one that closes.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn id_of(from: &Session, args: Value) -> String {
    let receipt = from.call("post_message", args).await.json();
    receipt["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a post hands back its id: {receipt}"))
        .to_string()
}

async fn held(by: &Session, id: &str) -> Value {
    by.call("read_message", json!({"message_id": id}))
        .await
        .json()
}

/// How many messages a bot has sent, read off its own outbox.
async fn sent(by: &Session) -> usize {
    let listed = by
        .call("list_sent", json!({"include_bodies": false}))
        .await
        .json();
    listed["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("an outbox lists messages: {listed}"))
        .len()
}

async fn counts(of: &Session) -> Value {
    of.call("read_mailbox", json!({"counts_only": true}))
        .await
        .json()["counts"]
        .clone()
}

#[tokio::test]
async fn a_replacement_that_cannot_stand_is_refused_and_writes_nothing() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    let gamma = story.as_bot("bot:gamma").await;

    let first = id_of(&otto, json!({"to": "gamma", "body": "Room four."})).await;
    let second = id_of(
        &otto,
        json!({"to": "gamma", "body": "Room nine.", "supersedes": &first}),
    )
    .await;
    let aside = id_of(&otto, json!({"to": "gamma", "body": "Sent twice."})).await;
    gamma
        .call(
            "mark_processed",
            json!({"message_id": &aside, "quarantine": "posted twice"}),
        )
        .await;
    let before = (counts(&gamma).await, sent(&otto).await, sent(&marge).await);

    // Somebody else's message is not this sender's to replace.
    marge
        .refused(
            "post_message",
            json!({"to": "gamma", "body": "Room one.", "supersedes": &second}),
        )
        .await
        .says(&second)
        .says("in_reply_to");
    // A message already replaced names the one that replaced it.
    otto.refused(
        "post_message",
        json!({"to": "gamma", "body": "Room two.", "supersedes": &first}),
    )
    .await
    .says(&second);
    // An id that names nothing.
    otto.refused(
        "post_message",
        json!({"to": "gamma", "body": "Room three.", "supersedes": "abcdefgh23456789"}),
    )
    .await
    .says("abcdefgh23456789");
    // A message set aside says so to its author, and keeps who did it and why in its box.
    let told = otto
        .refused(
            "post_message",
            json!({"to": "gamma", "body": "Once only.", "supersedes": &aside}),
        )
        .await
        .json();
    assert_eq!(told["refusal_code"], "QuarantinedOnPurpose", "{told}");
    assert!(!told.to_string().contains("posted twice"), "{told}");
    assert!(told["quarantined_by"].is_null(), "{told}");

    assert_eq!(
        (counts(&gamma).await, sent(&otto).await, sent(&marge).await),
        before
    );
    let standing = held(&otto, &second).await;
    assert!(standing["superseded_by"].is_null(), "{standing}");

    // The newest one is the sender's to replace.
    let third = id_of(
        &otto,
        json!({"to": "gamma", "body": "Room five.", "supersedes": &second}),
    )
    .await;
    assert_eq!(held(&otto, &second).await["superseded_by"], third.as_str());

    otto.wrap("corrected a room number").await;
}

#[tokio::test]
async fn a_post_that_cannot_be_delivered_as_written_is_refused_and_writes_nothing() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.call(
        "add_entity",
        json!({"kind": "bot", "handle": "gamma", "name": "Gamma",
               "aliases": ["Nelson"], "source": "user-named"}),
    )
    .await;
    let gamma = story.as_bot("bot:gamma").await;

    // A reply to an id that names nothing.
    otto.refused(
        "post_message",
        json!({"to": "gamma", "body": "Yes.", "in_reply_to": "abcdefgh23456789"}),
    )
    .await
    .says("abcdefgh23456789");
    // A body no reader could be handed whole.
    otto.refused(
        "post_message",
        json!({"to": "gamma", "body": "k".repeat(200_000)}),
    )
    .await
    .says("put_document");
    // A subject past its length, and one of two lines.
    for subject in ["k".repeat(121), "the\nkiln".to_string()] {
        otto.refused(
            "post_message",
            json!({"to": "gamma", "subject": subject, "body": "It is cold."}),
        )
        .await;
    }
    // An alias is a second name and no address: the refusal gives the handle.
    otto.refused(
        "post_message",
        json!({"to": "nelson", "body": "It is cold."}),
    )
    .await
    .says("bot:gamma");
    // A name that is no handle.
    otto.refused(
        "post_message",
        json!({"to": "In Box!", "body": "It is cold."}),
    )
    .await
    .says("In Box!");

    assert_eq!(sent(&otto).await, 0);
    assert_eq!(counts(&gamma).await["new"], 0);

    // The longest subject that fits lands.
    otto.call(
        "post_message",
        json!({"to": "gamma", "subject": "k".repeat(120), "body": "It is cold."}),
    )
    .await;
    assert_eq!(sent(&otto).await, 1);
    assert_eq!(counts(&gamma).await["new"], 1);

    otto.wrap("wrote to gamma").await;
}

#[tokio::test]
async fn a_reply_closes_mail_in_the_posters_own_box_read_or_not_and_no_other() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:marge", "Marge").await;
    let gamma = story.as_bot("bot:gamma").await;
    let marge = story.as_bot("bot:marge").await;

    let question = id_of(&otto, json!({"to": "gamma", "body": "Is it warm?"})).await;

    // Marge answers a question that sits in gamma's box: it stays as it was.
    let aside = marge
        .call(
            "post_message",
            json!({"to": "otto", "body": "I think so.", "in_reply_to": &question}),
        )
        .await
        .json();
    assert!(aside.get("closed").is_none(), "{aside}");
    assert_eq!(counts(&gamma).await["new"], 1);

    // Gamma answers it from its own box before reading it.
    let answered = gamma
        .call(
            "post_message",
            json!({"to": "otto", "body": "It is warm.", "in_reply_to": &question}),
        )
        .await
        .json();
    assert_eq!(
        answered["closed"]["answered"],
        question.as_str(),
        "{answered}"
    );
    assert_eq!(held(&gamma, &question).await["state"], "processed");

    otto.wrap("asked about the kiln").await;
}

#[tokio::test]
async fn a_newer_word_on_a_thread_closes_only_that_senders_read_messages() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:marge", "Marge").await;
    let gamma = story.as_bot("bot:gamma").await;
    let marge = story.as_bot("bot:marge").await;

    let question = id_of(&otto, json!({"to": "gamma", "body": "Is it warm?"})).await;
    let reply = |body: &str| json!({"to": "otto", "body": body, "in_reply_to": &question});
    let gammas = id_of(&gamma, reply("Warming.")).await;
    let marges = id_of(&marge, reply("I doubt it.")).await;
    otto.drain().await;

    let newer = gamma
        .call("post_message", reply("It is warm."))
        .await
        .json();
    assert_eq!(
        newer["closed"]["older_on_the_thread"],
        json!([&gammas]),
        "{newer}"
    );
    assert_eq!(held(&otto, &gammas).await["state"], "processed");
    assert_eq!(held(&otto, &marges).await["state"], "read");

    otto.wrap("heard from both").await;
}

/// **A new post is found by a search and delivered once**, to a box that the
/// release notes of a start already hold mail in.
#[tokio::test]
async fn a_post_behind_the_release_notes_is_found_and_delivered_once() {
    let (story, s) = Story::begin_with_session("bot:otto").await;

    // ── the assistant has dealt with the release notes the start left it ────
    // They come first in the box and fill the answer ceiling, so the message
    // this story is about would otherwise be named in `not_shown` and not carried.
    let assistant = story.as_bot("bot:assistant").await;
    let notes = assistant.drain().await.json();
    let left_out = notes["not_shown"]["ids"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for note in notes["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(&left_out)
    {
        let id = note["id"].as_str().or(note.as_str()).expect("a note id");
        assistant.processed(id, "read").await;
    }

    let id = s
        .post(
            "assistant",
            "the kiln",
            "the kiln is lit and the glaze is ready",
        )
        .await;
    assert!(!id.is_empty(), "the post hands back its id");

    // ── a search over mail finds it ─────────────────────────────────────────
    let found = s.find_including_mail("glaze").await;
    found
        .says("\"hit\":\"message\"")
        .says(&format!("\"id\":\"{id}\""));

    // ── and the one it was sent to takes delivery of it, once ───────────────
    assistant.drain().await.says("the kiln").says(&id);
    assistant.drain().await.never_says("the glaze is ready");

    s.wrap("posted behind the release notes, and found and read once")
        .await;
}
