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
