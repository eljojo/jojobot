//! "A write that was refused before is still refused, and one that named a thing another way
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

/// An edge to a name a thing was renamed from reaches the thing.
#[tokio::test]
async fn an_edge_to_a_retired_name_reaches_the_thing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:gamma", "Gamma").await;
    s.add("thing:alpha", "Alpha").await;
    let note = written(&s, "thing:alpha", "is about it", json!({})).await;
    s.call(
        "rename_entity",
        json!({"handle": "topic:gamma", "to": "topic:delta"}),
    )
    .await;

    let edited = s
        .call(
            "update_fact",
            json!({"address": note, "shape": "about", "object": "topic:gamma"}),
        )
        .await
        .json();
    assert_eq!(edited["success"], true, "{edited}");
}
