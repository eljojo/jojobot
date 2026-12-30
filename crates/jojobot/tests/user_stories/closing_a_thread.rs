//! "I answered that. Why is the old report still on my list?"
//!
//! A reply closes what it answers when that message sits in the sender's own
//! box. It also closes the sender's older messages on the same thread that the
//! reader has read and not closed. The receipt names each message it closed.
//! A message the sender cannot close is named with the reason.
//!
//! **Every close is paired with a message that stays**: the unread one beside
//! the read one, the reply that closes nothing beside the reply that closes.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn reply(from: &Session, to: &str, body: &str, answers: &str) -> Value {
    from.call(
        "post_message",
        json!({"to": to, "body": body, "in_reply_to": answers}),
    )
    .await
    .json()
}

async fn held(by: &Session, id: &str) -> Value {
    by.call("read_message", json!({"message_id": id}))
        .await
        .json()
}

fn id_of(receipt: &Value) -> String {
    receipt["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a post hands back its id: {receipt}"))
        .to_string()
}

#[tokio::test]
async fn a_reply_closes_what_it_answers_and_the_senders_older_read_mail_on_the_thread() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;

    let question = otto.post("gamma", "The kiln", "Is the kiln warm?").await;
    gamma.drain().await;

    // A post that answers nothing closes nothing.
    let unrelated = gamma.post("otto", "The flue", "The flue is clear.").await;

    // The reply closes the question, which sits in the replier's own box.
    let first = reply(&gamma, "otto", "Warming now.", &question).await;
    assert_eq!(first["closed"]["answered"], question.as_str(), "{first}");
    assert!(
        first["closed"].get("older_on_the_thread").is_none(),
        "{first}"
    );
    let first = id_of(&first);
    let closed = held(&gamma, &question).await;
    assert_eq!(closed["state"], "processed", "{closed}");
    assert!(
        closed["notes"]
            .as_str()
            .is_some_and(|notes| notes.contains(&first)),
        "the note names the reply: {closed}"
    );

    // Otto reads the first answer and does not close it.
    otto.drain().await;

    // A second answer that nobody has read yet.
    let second = reply(&gamma, "otto", "Nearly there.", &question).await;
    assert_eq!(
        second["closed"]["older_on_the_thread"],
        json!([&first]),
        "{second}"
    );
    assert!(
        second["closed"].get("answered").is_none(),
        "the question was closed already: {second}"
    );
    let second = id_of(&second);

    // The third closes neither: the first is closed and the second is unread.
    let third = reply(&gamma, "otto", "It is warm.", &question).await;
    assert!(third.get("closed").is_none(), "{third}");
    let third = id_of(&third);

    let older = held(&otto, &first).await;
    assert_eq!(older["state"], "processed", "{older}");
    assert!(
        older["notes"]
            .as_str()
            .is_some_and(|notes| notes.contains(&second)),
        "the note names the newer message: {older}"
    );
    // The two unread answers and the message off the thread are all delivered.
    let delivered = otto.drain().await.json();
    let waiting: Vec<&str> = delivered["messages"]
        .as_array()
        .expect("a delivery holds messages")
        .iter()
        .filter_map(|message| message["id"].as_str())
        .collect();
    assert_eq!(waiting, [&second, &third], "{delivered}");
    let off_thread = held(&otto, &unrelated).await;
    assert_eq!(off_thread["state"], "read", "{off_thread}");

    otto.wrap("asked about the kiln").await;
}

#[tokio::test]
async fn a_reply_to_a_message_set_aside_says_why_it_stays_open() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;

    let stray = otto.post("gamma", "Twice", "Posted by mistake.").await;
    gamma
        .call(
            "mark_processed",
            json!({"message_id": &stray, "quarantine": "posted twice"}),
        )
        .await;

    let answered = reply(&gamma, "otto", "Which one is real?", &stray).await;
    assert_eq!(
        answered["state"], "new",
        "the reply still lands: {answered}"
    );
    assert_eq!(
        answered["closed"]["not_closed"]["id"],
        stray.as_str(),
        "{answered}"
    );
    assert!(
        answered["closed"]["not_closed"]["why"]
            .as_str()
            .is_some_and(|why| why.contains("aside")),
        "{answered}"
    );
    assert!(answered["closed"].get("answered").is_none(), "{answered}");

    otto.wrap("sent one message twice").await;
}

/// **That a message was set aside is told to its reader and its author alone.** Gamma sets aside
/// what Otto sent. Otto answers it and is told why it stays open. Delta, who may not read it,
/// answers it too, and the receipt says nothing of it.
#[tokio::test]
async fn a_reply_by_a_stranger_does_not_learn_that_a_message_was_set_aside() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:delta", "Delta").await;
    let gamma = story.as_bot("bot:gamma").await;
    let delta = story.as_bot("bot:delta").await;
    let stray = otto.post("gamma", "Twice", "Posted by mistake.").await;
    let aside = json!({"message_id": &stray, "quarantine": "posted twice"});
    gamma.call("mark_processed", aside).await;

    let authors = reply(&otto, "gamma", "Leave that one.", &stray).await;
    assert_eq!(
        authors["closed"]["not_closed"]["id"],
        stray.as_str(),
        "{authors}"
    );
    let strangers = reply(&delta, "gamma", "What was that one?", &stray).await;
    assert_eq!(strangers["state"], "new", "the reply lands: {strangers}");
    assert!(!strangers.to_string().contains("aside"), "{strangers}");
    assert!(
        strangers["closed"].get("not_closed").is_none(),
        "{strangers}"
    );
    otto.wrap("sent one message twice").await;
}

/// A form that sends every argument sends empty ones for those it does not use.
#[tokio::test]
async fn a_blank_reply_or_replacement_id_is_read_as_none() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;

    let sent = otto
        .call(
            "post_message",
            json!({"to": "gamma", "body": "The kiln is cold.",
                   "in_reply_to": "  ", "supersedes": ""}),
        )
        .await
        .json();
    assert_eq!(sent["state"], "new", "{sent}");
    assert!(sent.get("closed").is_none(), "{sent}");

    let gamma = story.as_bot("bot:gamma").await;
    let read = held(&gamma, &id_of(&sent)).await;
    assert!(read["in_reply_to"].is_null(), "{read}");
    assert!(read["supersedes"].is_null(), "{read}");

    otto.wrap("posted from a form").await;
}
