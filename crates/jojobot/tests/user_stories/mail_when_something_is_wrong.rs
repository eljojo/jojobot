//! "Something is wrong with this mail. What do I still have, and what do I do?"
//!
//! A save that fails, a message the store cannot read, a message too long to
//! fit an answer, and the run that left a message.

use serde_json::{Value, json};

use jojobot_domain::mailbox::NewMessage;
use jojobot_domain::memory::EntityId;
use jojobot_domain::text::ANSWER_CEILING;

use super::dsl::{Session, Story};

async fn answer(who: &Session, tool: &str, args: Value) -> Value {
    who.call(tool, args).await.json()
}

/// A message left in the store past the verbs, with no run that posted it.
fn left(to: &str, body: String) -> NewMessage {
    NewMessage {
        to: EntityId(to.into()),
        body,
        subject: None,
        sender: "bot:otto".into(),
        sent_at: "2026-01-01T00:00:00Z".parse().expect("a time"),
        in_reply_to: None,
        supersedes: None,
        posted_by_session: None,
    }
}

#[tokio::test]
async fn a_reply_whose_save_failed_is_made_whole_by_sending_it_again() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let asked = otto.post("gamma", "Kiln", "Is the kiln free?").await;
    let gamma = story.as_bot("bot:gamma").await;
    gamma.drain().await;
    let waiting = otto.post("gamma", "Paint", "The paint came.").await;

    let reply = json!({
        "to": "otto", "body": "Free on Friday.", "in_reply_to": &asked,
        "request_id": "reply-1",
    });

    // ── the save fails: no reply, nothing closed, nothing delivered ─────────
    story.fails_the_next_whole_commit();
    let failed = gamma.refused("post_message", reply.clone()).await;
    failed.holds_at("/fix_by", "retry");
    assert_eq!(story.mail_held_by("bot:otto").await, (0, 0, 0));
    assert_eq!(story.mail_held_by("bot:gamma").await, (1, 1, 0));

    // ── the same call again lands all three ─────────────────────────────────
    let sent = answer(&gamma, "post_message", reply).await;
    assert_eq!(story.mail_held_by("bot:otto").await, (1, 0, 0), "{sent}");
    assert_eq!(story.mail_held_by("bot:gamma").await, (0, 1, 1), "{sent}");
    assert_eq!(sent["closed"]["answered"], asked, "{sent}");
    assert_eq!(sent["your_mail"]["messages"][0]["id"], waiting, "{sent}");

    otto.wrap("asked about the kiln").await;
}

#[tokio::test]
async fn a_damaged_message_is_named_to_its_owner_and_only_counted_to_others() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:sigma", "Sigma").await;
    otto.add("bot:marge", "Marge").await;
    let sigma = story.as_bot("bot:sigma").await;
    story.mail_is_unreadable_in("bot:sigma", "4212").await;
    story.mail_is_unreadable_in("bot:marge", "4213").await;
    // What the store said of the row. No answer repeats it.
    let store_words = "row on the page";

    // ── read and retire its own: the id, and a person ───────────────────────
    for (tool, args) in [
        ("read_message", json!({"message_id": "4212"})),
        ("mark_processed", json!({"message_id": "4212"})),
    ] {
        let refused = sigma.refused(tool, args).await;
        refused.says("4212").never_says(store_words);
        refused.holds_at("/fix_by", "person");
    }
    // ── another's: nothing of the store's ───────────────────────────────────
    for (tool, args) in [
        ("read_message", json!({"message_id": "4213"})),
        ("mark_processed", json!({"message_id": "4213"})),
    ] {
        sigma.refused(tool, args).await.never_says(store_words);
    }

    // ── the poll names its own and says nothing of the other ────────────────
    let polled = sigma
        .call("read_mailbox", json!({"counts_only": true}))
        .await;
    polled
        .says("4212")
        .never_says("4213")
        .never_says(store_words);

    // ── the sent listing names its own and counts the other ─────────────────
    let listed = sigma.call("list_sent", json!({})).await;
    listed
        .says("4212")
        .says("person")
        .never_says("4213")
        .never_says(store_words);
    assert_eq!(
        listed.json()["unreadable_elsewhere"]["count"],
        1,
        "{}",
        listed.json()
    );

    // ── and so does a start ─────────────────────────────────────────────────
    let (boot, _) = story
        .call("start_here", json!({"bot": "sigma", "resume": "new"}))
        .await;
    boot.says("4212").never_says("4213").never_says(store_words);

    otto.wrap("met the damage").await;
}

#[tokio::test]
async fn a_reply_to_a_damaged_message_lands_and_names_what_stays_open() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;
    story.mail_is_unreadable_in("bot:sigma", "4212").await;

    let sent = answer(
        &sigma,
        "post_message",
        json!({"to": "otto", "body": "I cannot read it.", "in_reply_to": "4212"}),
    )
    .await;
    assert_eq!(sent["state"], "new", "{sent}");
    assert_eq!(sent["closed"]["not_closed"]["id"], "4212", "{sent}");
    assert_eq!(story.mail_held_by("bot:otto").await, (1, 0, 0), "{sent}");

    otto.wrap("heard of the damage").await;
}

#[tokio::test]
async fn a_message_over_the_ceiling_opens_by_id_and_a_poll_leaves_it_waiting() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let body = vec!["kiln"; ANSWER_CEILING / 4].join(" ");
    let huge = story
        .mail_store()
        .leave(left("bot:gamma", body.clone()))
        .await;
    let gamma = story.as_bot("bot:gamma").await;

    gamma
        .call("read_mailbox", json!({"counts_only": true}))
        .await;
    assert_eq!(story.mail_held_by("bot:gamma").await, (1, 0, 0));

    let (opened, size) = gamma
        .answer_and_size("read_message", json!({"message_id": &huge.id.0}))
        .await;
    assert!(size > ANSWER_CEILING, "{size}");
    assert_eq!(opened["body"], body.as_str(), "the body comes whole");
    assert!(
        opened["over_budget"].as_u64() > Some(ANSWER_CEILING as u64),
        "{}",
        opened["over_budget"]
    );
    assert_eq!(story.mail_held_by("bot:gamma").await, (0, 1, 0));

    otto.wrap("left a long one").await;
}

#[tokio::test]
async fn a_message_names_the_run_that_posted_it_to_every_other_run() {
    let (story, first) = Story::begin_with_session("bot:otto").await;
    first.add("bot:gamma", "Gamma").await;
    let posted = first.post("gamma", "Kiln", "Room four.").await;
    let second = story.as_bot("bot:otto").await;
    let by_id = json!({"message_id": &posted});

    let own = answer(&first, "read_message", by_id.clone()).await;
    assert!(own.get("written_by_other_run").is_none(), "{own}");
    let other = answer(&second, "read_message", by_id).await;
    assert_eq!(other["written_by_other_run"]["run"], first.run(), "{other}");

    // A stored message that no run posted says nothing of a run.
    let runless = story
        .mail_store()
        .leave(left("bot:gamma", "No run.".into()))
        .await;
    let gamma = story.as_bot("bot:gamma").await;
    let read = answer(&gamma, "read_message", json!({"message_id": &runless.id.0})).await;
    assert_eq!(read["body"], "No run.", "{read}");
    assert!(read.get("written_by_other_run").is_none(), "{read}");

    first.wrap("left the room number").await;
}
