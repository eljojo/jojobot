//! "I ask about one thing and want everything it holds: in the order it was
//! said, marked where it has gone stale or changed, and honest about what the
//! answer leaves out."
//!
//! **One read of one thing with its records**: `recall` with `subject` and
//! `facts: true`.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

const SUBJECT: &str = "topic:alpha";

/// The record with these words, as the read serves it.
fn record(answer: &Value, content: &str) -> Value {
    answer["objects"][0]["facts"]
        .as_array()
        .expect("the records")
        .iter()
        .find(|fact| fact["content"] == content)
        .unwrap_or_else(|| panic!("no record says {content:?}: {answer}"))
        .clone()
}

async fn read(s: &Session, extra: Value) -> Value {
    let mut args = json!({"subject": SUBJECT, "facts": true});
    for (key, value) in extra.as_object().expect("arguments") {
        args[key] = value.clone();
    }
    s.call("recall", args).await.json()
}

#[tokio::test]
async fn records_read_back_in_the_order_said_and_say_when_they_went_stale_or_changed() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.fact(SUBJECT, "first said").await;
    let second = s.fact(SUBJECT, "second said").await;
    s.call(
        "capture",
        json!({"subject": SUBJECT, "content": "third said", "provenance": "testimony",
               "stale_after": "2020-01-01"}),
    )
    .await;
    s.call(
        "update_fact",
        json!({"address": second, "content": "second said, then corrected"}),
    )
    .await;

    let back = read(&s, json!({})).await;
    let said: Vec<&str> = back["objects"][0]["facts"]
        .as_array()
        .expect("the records")
        .iter()
        .filter_map(|fact| fact["content"].as_str())
        .collect();
    assert_eq!(
        said,
        ["first said", "second said, then corrected", "third said"],
        "{back}"
    );
    let first = record(&back, "first said");
    assert!(first.get("stale").is_none(), "{first}");
    assert!(first.get("revised").is_none(), "{first}");
    let stale = record(&back, "third said");
    assert_eq!(stale["stale"], true, "{stale}");
    assert!(stale["stale_note"].is_string(), "{stale}");
    let corrected = record(&back, "second said, then corrected");
    assert_eq!(corrected["revised"], true, "{corrected}");
}

#[tokio::test]
async fn asking_for_one_status_says_how_many_records_the_other_holds() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.fact(SUBJECT, "still true").await;
    let retired = s.fact(SUBJECT, "no longer true").await;
    s.call(
        "update_fact",
        json!({"address": retired, "status": "archived"}),
    )
    .await;

    let back = read(&s, json!({"status": "archived"})).await;
    let object = &back["objects"][0];
    assert_eq!(object["facts_status"], "archived", "{back}");
    assert_eq!(object["active_left_out"]["count"], 1, "{back}");
    assert_eq!(object["facts"].as_array().map(Vec::len), Some(1), "{back}");

    // A status nobody has is refused, and the refusal names it.
    s.refused(
        "recall",
        json!({"subject": SUBJECT, "facts": true, "status": "bogus"}),
    )
    .await
    .says("bogus");

    // An offset past the last record returns none, and says how many there are.
    let past = read(&s, json!({"offset": 9})).await;
    assert_eq!(
        past["objects"][0]["facts"].as_array().map_or(0, Vec::len),
        0,
        "{past}"
    );
    let said = past["past_the_end"].as_str().expect("past the end");
    assert!(said.contains('9') && said.contains('2'), "{said}");
}

#[tokio::test]
async fn a_read_narrowed_to_some_records_says_the_thing_holds_more() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.call(
        "capture",
        json!({"subject": SUBJECT, "content": "counted", "provenance": "testimony",
               "fields": {"subject": "counting"}}),
    )
    .await;
    s.fact(SUBJECT, "not counted").await;

    let back = read(
        &s,
        json!({"fields": [{"key": "subject", "value": "counting", "scope": "record"}]}),
    )
    .await;
    let object = &back["objects"][0];
    assert_eq!(object["facts"].as_array().map(Vec::len), Some(1), "{back}");
    assert!(object["scoped_out"].is_string(), "{back}");
}

#[tokio::test]
async fn an_archived_thing_says_when_and_how_to_bring_it_back() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.fact(SUBJECT, "kept").await;
    s.call(
        "archive_entity",
        json!({"handle": SUBJECT, "reason": "filed by mistake"}),
    )
    .await;

    let back = read(&s, json!({})).await;
    let archived = &back["objects"][0]["archived"];
    assert!(archived["at"].is_string(), "{back}");
    assert!(archived["how_to_restore"].is_string(), "{back}");
}

#[tokio::test]
async fn a_thing_put_off_says_until_when() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.call(
        "capture",
        json!({"subject": SUBJECT, "content": "put off", "provenance": "testimony",
               "sets": {"snoozed_until": "2099-01-01"}}),
    )
    .await;

    let back = read(&s, json!({})).await;
    let snooze = &back["objects"][0]["snooze"];
    assert_eq!(snooze["until"], "2099-01-01", "{back}");
    assert_eq!(snooze["in_force"], false, "{back}");
}

#[tokio::test]
async fn the_newer_of_two_live_holders_is_listed_first() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("event:krusty-fest", "Krusty Fest").await;
    s.add("person:milhouse", "Milhouse").await;
    s.add("person:apu", "Apu").await;
    for (holder, day) in [
        ("person:milhouse", "2026-01-05"),
        ("person:apu", "2026-02-05"),
    ] {
        s.call(
            "capture",
            json!({"subject": holder, "content": "holds a pass", "provenance": "testimony",
                   "recorded_at": day, "sets": {"admits": "event:krusty-fest"}}),
        )
        .await;
    }

    let back = s.recall("event:krusty-fest").await.json();
    let items = &back["objects"][0]["held"]["items"];
    assert_eq!(items[0]["holder"], "person:apu", "{back}");
    assert_eq!(items[1]["holder"], "person:milhouse", "{back}");
}

#[tokio::test]
async fn two_questions_that_disagree_in_one_read_are_refused() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.add("topic:beta", "Beta").await;
    let elsewhere = s.fact("topic:beta", "said of beta").await;

    s.refused(
        "recall",
        json!({"subject": SUBJECT, "history": "status", "history_record": elsewhere}),
    )
    .await
    .says("history_record");
    s.refused("recall", json!({"subject": SUBJECT, "built_on": elsewhere}))
        .await
        .says(SUBJECT)
        .says("topic:beta");
    s.refused(
        "recall",
        json!({"subject": SUBJECT, "history_record": "topic:beta"}),
    )
    .await
    .says(SUBJECT)
    .says("topic:beta");
}

#[tokio::test]
async fn an_unlinked_thing_that_shares_rare_words_is_offered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(SUBJECT, "Alpha").await;
    s.add("topic:beta", "Beta").await;
    let words = "calibrates the quixotic hydrometer against a zymurgy chart";
    s.fact(SUBJECT, words).await;
    s.fact("topic:beta", words).await;

    let back = read(&s, json!({})).await;
    assert_eq!(back["related"][0]["id"], "topic:beta", "{back}");
    assert_eq!(back["related"][0]["name"], "Beta", "{back}");
}
