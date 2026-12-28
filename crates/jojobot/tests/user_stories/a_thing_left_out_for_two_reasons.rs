//! "I archived a thing that I had filed twice. Where does a listing count it?"

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn made(s: &Session, handle: &str, parent: Option<&str>) {
    let (kind, name) = handle.split_once(':').expect("a handle");
    let mut args = json!({"kind": kind, "handle": handle, "name": name,
                          "source": "user-named"});
    match parent {
        Some(parent) => args["parent"] = json!(parent),
        None => args["root"] = json!(true),
    }
    s.call("add_entity", args).await;
}

/// A thing that is both folded into another and archived is one thing left out,
/// and a read under its parent counts it as archived only.
#[tokio::test]
async fn a_folded_and_archived_thing_under_a_parent_is_counted_as_archived() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "place:alpha", None).await;
    made(&s, "thing:sigma", Some("place:alpha")).await;
    made(&s, "thing:gamma", None).await;
    s.call(
        "archive_entity",
        json!({"handle": "thing:sigma", "reason": "gone"}),
    )
    .await;
    s.merge_entities("thing:sigma", "thing:gamma", "one thing, filed twice", None)
        .await;

    let read: Value = s
        .call(
            "recall",
            json!({"kind": "thing", "parent": "place:alpha", "reship": true}),
        )
        .await
        .json();

    assert_eq!(read["archived_excluded"], 1, "{read}");
    assert_eq!(read["merged_excluded"].as_u64().unwrap_or(0), 0, "{read}");
}
