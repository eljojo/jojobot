//! "I ask the same question after the upgrade. Do I get the same answer?"
//!
//! Each case holds one read as the server answers it. A case that fails on
//! another build names one answer that the build changed.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

async fn set(s: &Session, subject: &str, sets: Value) -> String {
    s.call(
        "capture",
        json!({"subject": subject, "content": "noted", "provenance": "testimony",
               "sets": sets}),
    )
    .await
    .field("address")
}

#[tokio::test]
async fn a_working_on_of_a_wrapped_run_leaves_no_facts_key() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.call(
        "journal",
        json!({"entry": "on it", "working_on": "work:alpha"}),
    )
    .await;
    s.call("wrap_session", json!({"story": "done for now"}))
        .await;
    let reader = story.as_bot("bot:assistant").await;

    let read = asked(&reader, json!({"subject": "bot:otto"})).await;

    let object = read["objects"][0].as_object().expect("an object");
    assert!(object.get("facts").is_none(), "{read}");
    assert!(read["working_on_note"].is_string(), "{read}");
}

/// Three writes of one key on one thing.
async fn painted(s: &Session) -> String {
    s.add("thing:alpha", "Alpha").await;
    let mut last = String::new();
    for colour in ["red", "green", "blue"] {
        last = set(s, "thing:alpha", json!({"colour": colour})).await;
    }
    last
}

#[tokio::test]
async fn a_cut_key_history_names_the_offset() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "history": "colour", "history_most": 1}),
    )
    .await;

    let history = &read["objects"][0]["history"];
    assert_eq!(history["not_shown"]["offset"], 1, "{read}");
}

#[tokio::test]
async fn a_key_filter_over_runs_does_not_change_what_is_withheld() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("working").await;
    let other = story.as_bot("bot:assistant").await;
    other.journal("working").await;

    let every = asked(&s, json!({"kind": "session"})).await;
    let none = asked(
        &s,
        json!({"kind": "session", "fields": [{"key": "focus", "value": "zebrafish"}]}),
    )
    .await;

    assert!(every["withheld"].as_u64() > Some(0), "{every}");
    assert_eq!(every["withheld"], none["withheld"], "{every}\n{none}");
}

#[tokio::test]
async fn an_unknown_key_in_a_where_over_runs_is_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("working").await;

    s.refused(
        "recall",
        json!({"kind": "session", "where": "zebrafish = 1"}),
    )
    .await;
}

#[tokio::test]
async fn overdue_on_one_thing_that_owes_nothing_gives_the_reason() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    let read = asked(&s, json!({"subject": "thing:alpha", "overdue": {}})).await;

    assert_eq!(read["count"], 0, "{read}");
    assert!(read["overdue_excluded_because"].is_object(), "{read}");
}

#[tokio::test]
async fn a_folded_piece_of_work_says_merged_and_not_whether_it_is_ready() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.add("work:omega", "Omega").await;
    s.merge_entities("work:alpha", "work:omega", "filed twice", None)
        .await;

    let read = asked(&s, json!({"subject": "work:alpha"})).await;

    assert_eq!(read["objects"][0]["status"], "merged", "{read}");
    assert!(read["objects"][0].get("ready").is_none(), "{read}");
}
