//! "I closed that message, and I wrote to them again. What came of it?"
//!
//! **A receipt of mail says what was done and what was not**: an outcome sent for a message that
//! was closed before is told as not kept, and a second word to the same reader is told as closing
//! the first one, never as an answer to it.

use serde_json::json;

use super::dsl::Story;

/// **A note on a message that is closed already is not kept, and the receipt says so.** The pair
/// is the note of the first call, which is kept.
#[tokio::test]
async fn a_note_on_a_closed_message_is_told_as_not_kept() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    let posted = s
        .call(
            "post_message",
            json!({"to": "bot:marge", "body": "the flue is cold"}),
        )
        .await;
    let id = posted.json()["id"].clone();

    let first = marge
        .call(
            "mark_processed",
            json!({"message_id": id, "notes": "swept it"}),
        )
        .await;
    assert_eq!(first.json()["notes"], "swept it", "{}", first.raw());
    assert!(first.json().get("delta").is_none(), "{}", first.raw());
    let again = marge
        .call(
            "mark_processed",
            json!({"message_id": id, "notes": "lit it"}),
        )
        .await;
    assert_eq!(again.json()["notes"], "swept it", "{}", again.raw());
    assert!(
        again.json()["delta"].to_string().contains("lit it"),
        "{}",
        again.raw()
    );

    // One closed with no note at all says it too.
    let posted = s
        .call(
            "post_message",
            json!({"to": "bot:marge", "body": "and the grate"}),
        )
        .await;
    let id = posted.json()["id"].clone();
    marge
        .call("mark_processed", json!({"message_id": id}))
        .await;
    let late = marge
        .call(
            "mark_processed",
            json!({"message_id": id, "notes": "too late"}),
        )
        .await;
    assert!(
        late.json()["delta"].to_string().contains("too late"),
        "{}",
        late.raw()
    );
}

/// **A second word on a thread closes the sender's first, which is no answer.** The pair is the
/// reader's own reply, which answers what stood in the reader's mail.
#[tokio::test]
async fn a_second_word_to_the_same_reader_closes_the_first_as_older() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    let marge = story.as_bot("bot:marge").await;
    let first = s
        .call(
            "post_message",
            json!({"to": "bot:marge", "body": "the flue is cold"}),
        )
        .await;
    let first = first.json()["id"].clone();
    marge.call("read_mailbox", json!({})).await;

    let more = json!({"to": "bot:marge", "body": "and it smokes", "in_reply_to": first});
    let more = s.call("post_message", more).await;
    let closed = &more.json()["closed"];
    assert_eq!(
        closed["older_on_the_thread"],
        json!([first]),
        "{}",
        more.raw()
    );
    assert!(closed.get("answered").is_none(), "{}", more.raw());

    let more = more.json()["id"].clone();
    let reply = json!({"to": "bot:otto", "body": "swept", "in_reply_to": more});
    let reply = marge.call("post_message", reply).await;
    assert_eq!(reply.json()["closed"]["answered"], more, "{}", reply.raw());
}
