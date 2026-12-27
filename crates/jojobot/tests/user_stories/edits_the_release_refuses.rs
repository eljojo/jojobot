//! "A write that the release refused is still refused, and one that named a thing another way
//! still reaches it."

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn written(s: &Session, subject: &str, content: &str, extra: Value) -> String {
    let mut args = json!({"subject": subject, "content": content, "provenance": "testimony"});
    for (key, value) in extra.as_object().into_iter().flatten() {
        args[key] = value.clone();
    }
    s.call("capture", args).await.field("address")
}

async fn held(s: &Session, subject: &str) -> Value {
    s.call("recall", json!({"subject": subject, "reship": true}))
        .await
        .json()["objects"][0]["fields"]
        .clone()
}

/// An archive that sends the day again would still take it off the promise.
#[tokio::test]
async fn an_archive_that_would_take_a_promise_day_off_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.call(
        "add_entity",
        json!({"kind": "promise", "handle": "alpha", "name": "Alpha", "source": "user-named",
               "parent": "bot:otto", "sets": {"promised_by": "2027-03-01"}}),
    )
    .await;
    let before = held(&s, "promise:alpha").await;

    s.refused(
        "update_fact",
        json!({"address": "promise:alpha#f1", "status": "archived",
               "sets": {"promised_by": "2027-03-01"}}),
    )
    .await;
    assert_eq!(held(&s, "promise:alpha").await, before);
}

/// An archive that uncovers `done` finishes the thing, and its list still has an open entry.
#[tokio::test]
async fn an_archive_that_uncovers_done_over_an_open_entry_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    written(
        &s,
        "project:alpha",
        "was finished",
        json!({"sets": {"status": "done"}}),
    )
    .await;
    let next = written(
        &s,
        "project:alpha",
        "opened again",
        json!({"sets": {"status": "next"}}),
    )
    .await;
    s.call(
        "add_entity",
        json!({"kind": "list", "handle": "packing", "name": "Packing", "source": "user-named",
               "parent": "project:alpha", "sets": {"tick": "sink"}}),
    )
    .await;
    written(&s, "list:packing", "tent", json!({})).await;
    let before = held(&s, "project:alpha").await;

    s.refused(
        "update_fact",
        json!({"address": next, "status": "archived", "sets": {"status": "next"}}),
    )
    .await;
    assert_eq!(held(&s, "project:alpha").await, before);
}

/// A bot does not write its own ceiling, not even with the value it already has, nor clear it.
#[tokio::test]
async fn a_bot_does_not_send_its_own_ceiling_even_unchanged() {
    for key in ["rule_seats", "thought_capacity"] {
        let (story, s) = Story::begin_with_session("bot:otto").await;
        s.add("bot:delta", "Delta").await;
        let mut ceiling = json!({});
        ceiling[key] = json!("3");
        written(
            &s,
            "bot:delta",
            "has room for three",
            json!({"sets": ceiling}),
        )
        .await;
        let delta = story.as_bot("bot:delta").await;
        let own = written(&delta, "bot:delta", "a note of its own", json!({})).await;
        let before = held(&delta, "bot:delta").await;

        delta
            .refused("update_fact", json!({"address": own, "sets": ceiling}))
            .await;
        delta
            .refused(
                "update_fact",
                json!({"address": own, "clear_fields": [key]}),
            )
            .await;
        assert_eq!(held(&delta, "bot:delta").await, before, "{key}");
    }
}

/// Two marks made one at a time, then both in one call under one request id.
#[tokio::test]
async fn a_bulk_review_under_a_request_id_marks_every_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:alpha", "Alpha").await;
    s.add("topic:beta", "Beta").await;
    written(&s, "topic:alpha", "a note", json!({})).await;
    written(&s, "topic:beta", "a note", json!({})).await;
    let defrag = story.as_bot("bot:defrag").await;
    for handle in ["topic:alpha", "topic:beta"] {
        defrag
            .call("update_entity", json!({"handle": handle, "reviewed": true}))
            .await;
    }
    let both = json!({"handle": "topic:alpha,topic:beta", "reviewed": true,
                      "request_id": "review-both"});
    let first = defrag.call("update_entity", both.clone()).await.json();
    assert_eq!(first["reviewed"]["count"], 2, "{first}");
    assert!(!first.to_string().contains("blocked"), "{first}");
}
