//! "I ask the same question after the upgrade. Do I get the same answer?"
//!
//! Each case holds one read as the server answers it. A case that fails on
//! another build names one answer that the build changed.

use jojobot_domain::memory::EntityId;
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

async fn linked(s: &Session, from: &str, to: &str) {
    s.call(
        "capture",
        json!({"subject": from, "content": "beside it", "provenance": "testimony",
               "shape": "connection", "object": to}),
    )
    .await;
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

#[tokio::test]
async fn a_thing_that_is_no_bot_answers_charter_with_its_page() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    story
        .writes()
        .set_prose(&EntityId("thing:alpha".into()), "A zebrafish page.", None)
        .await
        .expect("the page is set");

    let read = asked(&s, json!({"subject": "thing:alpha", "charter": true})).await;

    assert!(read.to_string().contains("zebrafish"), "{read}");
}

#[tokio::test]
async fn backing_left_out_by_a_view_is_named_in_its_own_key() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    set(&s, "thing:alpha", json!({"colour": "red", "gauge": "7"})).await;
    s.add("view:omega", "Omega").await;
    set(
        &s,
        "view:omega",
        json!({"selects": "thing", "shows_keys": "colour"}),
    )
    .await;

    let read = asked(&s, json!({"view": "omega", "backing": true})).await;

    assert!(
        read["objects"][0]["fields_backing_left_out"].is_string(),
        "{read}"
    );
}

#[tokio::test]
async fn an_offset_past_one_things_claims_is_told_in_the_objects_words() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.fact("thing:alpha", "noted").await;
    s.add("thing:omega", "Omega").await;

    let one = asked(
        &s,
        json!({"subject": "thing:alpha", "facts": true, "offset": 9}),
    )
    .await;
    let kind = asked(&s, json!({"kind": "thing", "offset": 9})).await;

    let tail = |body: &Value| {
        body["past_the_end"]
            .as_str()
            .unwrap_or_else(|| panic!("the answer says it is past the end: {body}"))
            .to_string()
    };
    assert_ne!(tail(&one), tail(&kind), "{one}\n{kind}");
    assert!(tail(&one).contains("object's"), "{one}");
}

#[tokio::test]
async fn an_offset_on_a_thing_with_nothing_to_page_is_told() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "facts": true, "offset": 9}),
    )
    .await;

    assert!(read["past_the_end"].is_string(), "{read}");
}

#[tokio::test]
async fn a_review_mark_on_a_walked_thing_is_listed_there() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("thing:omega", "Omega").await;
    linked(&s, "thing:alpha", "thing:omega").await;
    story
        .as_bot("bot:defrag")
        .await
        .call(
            "update_entity",
            json!({"handle": "thing:omega", "reviewed": true}),
        )
        .await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "facts": true, "follow": {"direction": "out"}}),
    )
    .await;

    let walked = &read["objects"][0]["connected"][0];
    assert_eq!(walked["id"], "thing:omega", "{read}");
    assert!(walked.get("review_marks_left_out").is_none(), "{read}");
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
async fn a_cut_history_of_a_thing_row_says_older_and_names_no_offset() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    for name in ["Kappa", "Sigma"] {
        s.call(
            "update_entity",
            json!({"handle": "thing:alpha", "name": name}),
        )
        .await;
    }

    let read = asked(
        &s,
        json!({"history_record": "thing:alpha", "history_most": 1}),
    )
    .await;

    let history = &read["objects"][0]["entity_history"];
    assert!(history["older"].is_string(), "{read}");
    assert!(history.get("not_shown").is_none(), "{read}");
}

#[tokio::test]
async fn a_history_of_zero_writes_is_answered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "history": "colour", "history_most": 0}),
    )
    .await;

    assert_eq!(read["objects"][0]["history"]["shown"], 0, "{read}");
}

#[tokio::test]
async fn a_history_beside_facts_is_two_parts_and_the_limit_cuts_the_claims_only() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    painted(&s).await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "history": "colour", "facts": true, "limit": 1}),
    )
    .await;

    let object = &read["objects"][0];
    assert_eq!(object["facts"].as_array().map(Vec::len), Some(1), "{read}");
    assert_eq!(object["history"]["shown"], 3, "{read}");
}

#[tokio::test]
async fn one_named_week_of_usage_counts_the_other_weeks_as_withheld() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-07").await;
    let s = story.as_bot("bot:otto").await;
    s.journal("working").await;
    story.settle_counts().await;
    let later = story.restarted_pretending_it_is("2026-10-13").await;
    let s = later.as_bot("bot:otto").await;
    s.journal("working").await;
    later.settle_counts().await;

    let every = asked(&s, json!({"kind": "usage"})).await;
    assert!(every["count"].as_u64() >= Some(2), "{every}");
    let week = every["objects"][0]["id"].as_str().expect("a week");

    let one = asked(&s, json!({"subject": week})).await;

    assert!(one["withheld"].as_u64() > Some(0), "{one}");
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
async fn a_question_by_key_says_its_candidates_were_not_capped() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    set(&s, "thing:alpha", json!({"owner": "bot:otto"})).await;

    let read = asked(&s, json!({"answers_type": "project"})).await;

    assert_eq!(read["candidates_capped"], false, "{read}");
}

#[tokio::test]
async fn a_walked_bot_does_not_say_whether_its_charter_was_left_out() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    s.add("bot:gamma", "Gamma").await;
    linked(&s, "thing:alpha", "bot:gamma").await;

    let read = asked(
        &s,
        json!({"subject": "thing:alpha", "follow": {"direction": "out"}}),
    )
    .await;

    let walked = &read["objects"][0]["connected"][0];
    assert_eq!(walked["id"], "bot:gamma", "{read}");
    assert!(walked.get("charter_elided").is_none(), "{read}");
}

#[tokio::test]
async fn a_folded_thing_shows_an_empty_held_block() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:theta", "Theta").await;
    s.merge_entities("thing:gamma", "thing:theta", "filed twice", None)
        .await;

    let read = asked(&s, json!({"subject": "thing:gamma", "facts": true})).await;

    assert_eq!(read["objects"][0]["held"]["count"], 0, "{read}");
}

#[tokio::test]
async fn a_view_of_one_subject_read_past_its_end_counts_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;

    let read = asked(
        &s,
        json!({"view": "plan", "subject": "work:alpha", "offset": 9}),
    )
    .await;

    assert_eq!(read["count"], 0, "{read}");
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

#[tokio::test]
async fn the_ready_question_by_a_former_name_draws_no_dependencies() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:alpha", "Alpha").await;
    s.call(
        "rename_entity",
        json!({"handle": "work:alpha", "to": "work:sigma"}),
    )
    .await;
    let by = async |subject: &str| {
        s.call(
            "recall",
            json!({"view": "ready", "subject": subject, "reship": true}),
        )
        .await
        .json()
    };

    let former = by("work:alpha").await;
    let worn = by("work:sigma").await;

    assert!(worn["dependencies"].is_object(), "{worn}");
    assert!(former.get("dependencies").is_none(), "{former}");
}
