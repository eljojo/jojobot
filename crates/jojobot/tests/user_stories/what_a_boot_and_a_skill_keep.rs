//! "What does it remember about having told me?"
//!
//! A boot that only repeats a live key forgets nothing, a compaction report is
//! the first thing on the new total, and a skill read by nobody in particular
//! marks nothing.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn capture(s: &Session, content: &str) -> Vec<String> {
    s.call(
        "capture",
        json!({"subject": "person:lisa", "content": content}),
    )
    .await
    .teachings()
}

#[tokio::test]
async fn a_boot_that_repeats_a_live_key_teaches_nothing_again() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lisa", "Lisa").await;
    assert!(!capture(&s, "orders the pie").await.is_empty());

    // Naming a role makes this the boot of the run that already holds the key.
    let booted = s
        .call(
            "start_here",
            json!({"bot": "otto", "claim": "otto", "brief": true}),
        )
        .await
        .json();
    assert_eq!(booted["session"]["run"], s.run(), "{}", booted["session"]);

    assert!(capture(&s, "orders the donut").await.is_empty());
}

#[tokio::test]
async fn a_compaction_report_is_the_first_thing_on_the_new_total() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lisa", "Lisa").await;

    let (_, report) = s
        .answer_and_size("start_here", json!({"compacted": true, "brief": true}))
        .await;
    story.settle_counts().await;
    let listed: Value = s.call("list_runs", json!({})).await.json();

    let run = listed["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["run"] == s.run()))
        .unwrap_or_else(|| panic!("the run is listed: {listed}"));
    assert_eq!(
        run["served_since_compaction"]["characters"], report,
        "{run}"
    );
}
