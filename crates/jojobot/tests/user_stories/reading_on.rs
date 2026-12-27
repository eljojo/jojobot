//! "That was long, so I only got part of it. How big was it, and where is the
//! rest?"
//!
//! An answer counts what it served in characters, a message put aside says its
//! size in bytes, and a history that comes back in part names the way to the
//! rest.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// Characters that take more than one byte each, and two that JSON escapes.
const WIDE: &str = "é界\"\n";

async fn served_characters(story: &Story, s: &Session) -> (u64, usize) {
    story.settle_counts().await;
    let (listed, size) = s.answer_and_size("list_runs", json!({})).await;
    let served = listed["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["run"] == s.run()))
        .and_then(|run| run["served_lifetime"]["characters"].as_u64())
        .unwrap_or_else(|| panic!("the run lists what it was served: {listed}"));
    (served, size)
}

#[tokio::test]
async fn a_run_is_charged_the_characters_it_was_served_and_not_the_bytes() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.fact("thing:alpha", &"é界".repeat(100)).await;

    let (before, listing) = served_characters(&story, &s).await;
    let (read, size) = s
        .answer_and_size(
            "recall",
            json!({"subject": "thing:alpha", "facts": true, "reship": true}),
        )
        .await;
    let (after, _) = served_characters(&story, &s).await;

    assert!(
        read.to_string().len() > read.to_string().chars().count() + 200,
        "the answer holds more bytes than characters: {read}"
    );
    assert_eq!(after - before, (listing + size) as u64, "{read}");
}

#[tokio::test]
async fn a_message_put_aside_says_its_bytes_and_shows_a_head_of_characters() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let body = WIDE.repeat(100);
    let body = body.trim();

    let posted = s
        .call(
            "post_message",
            json!({"to": "gamma", "subject": "the shipment", "body": body}),
        )
        .await
        .json();
    let sent = s.call("list_sent", json!({"to": "gamma"})).await.json();

    for message in [&posted, &sent["messages"][0]] {
        assert_eq!(message["body_bytes"], body.len(), "{message}");
        let head = message["body_head"].as_str().expect("a head");
        assert_eq!(head.chars().count(), 120, "{message}");
        assert!(
            body.replace('\n', " ")
                .starts_with(head.trim_end_matches('…'))
        );
    }
}

fn writes(history: &Value) -> &Vec<Value> {
    history["writes"].as_array().expect("writes")
}

#[tokio::test]
async fn a_claim_history_read_in_part_reaches_older_writes_and_their_details() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    let address = s
        .call(
            "capture",
            json!({"subject": "thing:alpha", "content": "first", "details": "zebrafish",
                   "provenance": "testimony"}),
        )
        .await
        .field("address");
    for content in ["second", "third"] {
        s.call(
            "update_fact",
            json!({"address": address, "content": content, "provenance": "testimony"}),
        )
        .await;
    }
    let read = async |args: Value| s.call("recall", args).await.json();

    let part = read(json!({"history_record": address, "history_most": 1})).await;
    let history = &part["objects"][0]["record_history"];
    assert_eq!(history["count"], 3, "{part}");
    assert_eq!(history["shown"], 1, "{part}");
    assert_eq!(writes(history)[0]["content"], "third", "{part}");
    assert_eq!(history["not_shown"]["count"], 2, "{part}");
    assert_eq!(history["not_shown"]["offset"], 1, "{part}");
    assert!(writes(history)[0].get("details").is_none(), "{part}");
    // The count speaks of everything the thing holds, not of this page alone.
    assert_eq!(part["details_left_out"]["count"], 3, "{part}");

    let whole = read(json!({"history_record": address, "history_most": 3,
                            "details": true, "reship": true}))
    .await;
    let history = &whole["objects"][0]["record_history"];
    let contents: Vec<&str> = writes(history)
        .iter()
        .map(|write| write["content"].as_str().expect("content"))
        .collect();
    assert_eq!(contents, ["first", "second", "third"], "{whole}");
    assert!(history.get("not_shown").is_none(), "{whole}");
    assert_eq!(writes(history)[0]["details"], "zebrafish", "{whole}");
}

#[tokio::test]
async fn a_run_history_read_in_part_is_finished_from_the_offset_it_names() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for focus in ["counting", "packing", "shipping"] {
        s.call("journal", json!({"entry": "on it", "focus": focus}))
            .await;
    }
    let run = format!("session:{}", s.run());
    let read =
        async |args: Value| s.call("recall", args).await.json()["objects"][0]["history"].clone();

    let whole = read(json!({"subject": run, "history": "focus", "reship": true})).await;
    let total = whole["count"].as_u64().expect("a count");
    assert!(total >= 3, "{whole}");

    let mut args = json!({"subject": run, "history": "focus", "history_most": 2,
                          "reship": true});
    let mut positions = Vec::new();
    loop {
        let part = read(args.clone()).await;
        for write in writes(&part).iter().rev() {
            positions.push(write["position"].clone());
        }
        let Some(next) = part["not_shown"]["offset"].as_u64() else {
            break;
        };
        assert_eq!(next, positions.len() as u64, "{part}");
        assert_eq!(part["not_shown"]["count"], total - next, "{part}");
        args["offset"] = next.into();
    }
    positions.reverse();
    let every: Vec<Value> = writes(&whole)
        .iter()
        .map(|write| write["position"].clone())
        .collect();
    assert_eq!(positions, every, "{whole}");
}
