//! "I brought it back and said why. What did it take from me?"
//!
//! Each case holds what a restore does with its reason, as the server does it
//! today. A case that fails on another build names one answer that the build
//! changed.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn archived_thing() -> (Story, Session) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "filed twice"}),
    )
    .await;
    (story, s)
}

async fn thing(s: &Session) -> Value {
    s.call(
        "recall",
        json!({"subject": "thing:alpha", "facts": true, "reship": true}),
    )
    .await
    .json()["objects"][0]
        .clone()
}

async fn restores(reason: &str) {
    let (_story, s) = archived_thing().await;

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": reason, "restore": true}),
    )
    .await;

    let held = thing(&s).await;
    assert!(held.get("archived").is_none_or(Value::is_null), "{held}");
}

#[tokio::test]
async fn a_restore_takes_a_blank_reason() {
    restores("   ").await;
}

#[tokio::test]
async fn a_restore_takes_a_reason_over_two_hundred_characters() {
    restores(&"long ".repeat(60)).await;
}

#[tokio::test]
async fn a_restore_takes_a_reason_with_a_backtick() {
    restores("mended `badly`").await;
}

#[tokio::test]
async fn a_restore_takes_a_reason_with_a_forged_mention_mark() {
    restores("see @#k7h2mn").await;
}

#[tokio::test]
async fn a_mention_in_a_restore_reason_keeps_the_spelling_sent() {
    let (_story, s) = archived_thing().await;
    s.add("thing:kappa", "Kappa").await;

    s.call(
        "archive_entity",
        json!({"handle": "thing:alpha", "reason": "beside @thing:kappa", "restore": true}),
    )
    .await;
    s.call(
        "rename_entity",
        json!({"handle": "thing:kappa", "to": "thing:sigma"}),
    )
    .await;

    let held = thing(&s).await;
    let words = held["facts"][0]["content"].as_str().unwrap_or_default();
    assert!(words.contains("thing:kappa"), "{held}");
}
