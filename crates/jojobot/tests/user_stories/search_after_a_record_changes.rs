//! "I put it away, took it back out, closed the message. What does a search say
//! now?"
//!
//! A thing is archived and restored, a claim is taken back, and a message
//! changes state. Each is found as it stands now, one time.

use serde_json::{Value, json};

use super::dsl::{Session, Story};
use super::search_after_a_change_by_name::{carrying, hits};

async fn entity_hits(s: &Session, query: &str, handle: &str) -> usize {
    hits(s, query)
        .await
        .iter()
        .filter(|hit| hit["hit"] == "entity" && hit["id"] == handle)
        .count()
}

#[tokio::test]
async fn an_archived_thing_is_not_found_and_a_restored_one_is_found_one_time() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    assert_eq!(entity_hits(&s, "gamma", "thing:gamma").await, 1);

    s.call(
        "archive_entity",
        json!({"handle": "thing:gamma", "reason": "cracked"}),
    )
    .await;
    assert_eq!(entity_hits(&s, "gamma", "thing:gamma").await, 0);

    s.call(
        "archive_entity",
        json!({"handle": "thing:gamma", "reason": "mended", "restore": true}),
    )
    .await;
    assert_eq!(entity_hits(&s, "gamma", "thing:gamma").await, 1);
}

#[tokio::test]
async fn a_claim_taken_back_is_found_only_when_the_archive_is_asked_for() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    let claim = s.fact("thing:gamma", "painted vermilion").await;
    assert_eq!(carrying(&hits(&s, "vermilion").await, "vermilion"), 1);

    s.retract(&claim, "never painted").await;

    assert_eq!(carrying(&hits(&s, "vermilion").await, "vermilion"), 0);
    let asked = s
        .call(
            "search",
            json!({"query": "vermilion", "status": "archived"}),
        )
        .await
        .json();
    let asked = asked["results"].as_array().expect("results").clone();
    assert_eq!(carrying(&asked, "vermilion"), 1, "{asked:?}");
}

/// The state each message hit that carries `word` shows.
async fn states(s: &Session, word: &str) -> Vec<Value> {
    hits(s, word)
        .await
        .into_iter()
        .filter(|hit| hit["hit"] == "message" && hit.to_string().contains(word))
        .map(|hit| hit["state"].clone())
        .collect()
}

#[tokio::test]
async fn a_message_is_found_one_time_in_the_state_it_has_now() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;
    let first = s.post("bot:sigma", "a note", "the kiln is relined").await;
    assert_eq!(states(&s, "relined").await, [json!("new")]);

    sigma.drain().await;
    assert_eq!(states(&s, "relined").await, [json!("read")]);

    sigma.processed(&first, "done").await;
    assert_eq!(states(&s, "relined").await, [json!("processed")]);

    let old = s.post("bot:sigma", "a note", "the flue is blocked").await;
    s.call(
        "post_message",
        json!({"to": "bot:sigma", "body": "the flue is swept", "supersedes": old}),
    )
    .await;
    assert_eq!(states(&s, "blocked").await, [json!("superseded")]);
    assert_eq!(states(&s, "swept").await, [json!("new")]);

    let aside = s.post("bot:sigma", "a note", "the damper sticks").await;
    sigma
        .call(
            "mark_processed",
            json!({"message_id": aside, "quarantine": "not for this box"}),
        )
        .await;
    assert_eq!(states(&s, "damper").await, Vec::<Value>::new());
}
