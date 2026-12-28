//! "One question, and the answer holds things, pages, messages and runs. What leads?"

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn hits(s: &Session, asked: Value) -> Vec<Value> {
    s.call("search", asked).await.json()["results"]
        .as_array()
        .expect("a search answers with results")
        .clone()
}

fn kinds(found: &[Value]) -> Vec<&str> {
    found
        .iter()
        .map(|hit| hit["hit"].as_str().expect("a kind of hit"))
        .collect()
}

#[tokio::test]
async fn a_run_comes_after_a_page_that_holds_the_same_word() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("bot:omega", "Omega").await;
    s.journal("quuxwort").await;
    s.call(
        "set_charter",
        json!({"bot": "bot:omega",
               "prose": "Put the quuxwort back on the high shelf behind the old tin of paint."}),
    )
    .await;

    let found = hits(&s, json!({"query": "quuxwort", "limit": 20})).await;
    assert_eq!(kinds(&found), ["prose", "session"], "{found:?}");

    s.wrap("asked for a word of a run and of a page").await;
}

#[tokio::test]
async fn one_question_brings_messages_beside_the_other_hits() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.fact("thing:gamma", "the damper sticks").await;
    s.post("assistant", "a note", "the damper is hand-cut")
        .await;

    let found = hits(&s, json!({"query": "damper", "include_mail": true})).await;
    let mut kinds = kinds(&found);
    kinds.sort();
    assert_eq!(kinds, ["fact", "message"], "{found:?}");

    s.wrap("asked with the mail").await;
}

#[tokio::test]
async fn a_message_hit_says_its_subject_and_when_it_was_sent() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.post(
        "assistant",
        "the kiln slice",
        "the damper is still hand-cut",
    )
    .await;

    let found = hits(&s, json!({"query": "damper", "include_mail": true})).await;
    assert_eq!(found[0]["subject"], "the kiln slice", "{found:?}");
    assert!(
        found[0]["sent_at"]
            .as_str()
            .is_some_and(|sent| sent.parse::<jiff::Timestamp>().is_ok()),
        "{found:?}"
    );

    s.wrap("asked when it was sent").await;
}

#[tokio::test]
async fn a_replaced_message_says_so_until_its_replacement_is_set_aside() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;
    let old = s.post("bot:sigma", "a note", "the flue is blocked").await;
    let new = s
        .call(
            "post_message",
            json!({"to": "bot:sigma", "body": "the flue is swept", "supersedes": old}),
        )
        .await
        .field("id");

    let original = async || {
        let found = hits(
            &s,
            json!({"query": "blocked", "include_mail": true, "reship": true}),
        )
        .await;
        found[0].clone()
    };
    let replaced = original().await;
    assert_eq!(replaced["state"], "superseded", "{replaced}");

    sigma
        .call(
            "mark_processed",
            json!({"message_id": new, "quarantine": "not for this box"}),
        )
        .await;

    let restored = original().await;
    assert_eq!(restored["state"], "new", "{restored}");

    s.wrap("took the replacement back").await;
}
