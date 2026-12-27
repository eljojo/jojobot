//! "I named the thing and asked for more. Did it answer all of it?"
//!
//! A question beside a name is a question about that thing, so what a browse
//! answers a named read answers too. Each case asks one more thing beside a
//! name, or asks a run or a thread's decision something that is not about it.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn asked(s: &Session, mut args: Value) -> Value {
    args["reship"] = json!(true);
    s.call("recall", args).await.json()
}

async fn made(s: &Session, handle: &str, parent: Option<&str>, sets: Value) {
    let (kind, slug) = handle.split_once(':').expect("a handle");
    let mut args = json!({"kind": kind, "handle": slug, "name": slug,
                          "source": "user-named", "sets": sets});
    if let Some(parent) = parent {
        args["parent"] = json!(parent);
    }
    s.call("add_entity", args).await;
}

fn ids(answer: &Value) -> Vec<&str> {
    let objects = answer["objects"].as_array().expect("a list of objects");
    objects
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect()
}

/// The value one thing holds under a key is in use, asked of it by name.
#[tokio::test]
async fn a_named_thing_says_the_value_it_holds_under_a_key() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "thing:red-kite", None, json!({"color": "red"})).await;
    made(&s, "thing:blue-kite", None, json!({"color": "blue"})).await;

    let found = asked(&s, json!({"subject": "thing:red-kite", "values": "color"})).await;
    assert_eq!(found["values"]["key"], "color", "{found}");
    assert_eq!(
        found["values"]["in_use"],
        json!([{"value": "red", "things": 1}]),
        "{found}"
    );
}

/// A board asked of one piece of work still carries its words and its done count.
#[tokio::test]
async fn a_board_of_one_named_work_is_a_board() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:the-shed", "The shed").await;
    made(
        &s,
        "work:sigma",
        Some("project:the-shed"),
        json!({"status": "done"}),
    )
    .await;

    let found = asked(
        &s,
        json!({
            "view": "board", "inputs": {"project": "project:the-shed"}, "subject": "work:sigma",
        }),
    )
    .await;
    assert_eq!(ids(&found), ["work:sigma"], "{found}");
    assert_eq!(found["objects"][0]["finished"], true, "{found}");
    assert_eq!(found["board"]["done"], 1, "{found}");
}

/// **What was decided comes whole in front of its thread.** A filter on the thread's own
/// records takes nothing off the decision, and asking for pages does not add its page.
#[tokio::test]
async fn a_filter_on_a_thread_leaves_its_decisions_whole() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:flea", "Flea").await;
    made(&s, "decision:cabinets-oak", Some("topic:flea"), json!({})).await;
    s.fact("decision:cabinets-oak", "the cabinets are oak")
        .await;
    s.call(
        "capture",
        json!({
            "subject": "topic:flea", "content": "asked at the stall", "provenance": "testimony",
            "fields": {"channel": "stall"},
        }),
    )
    .await;

    for more in [
        json!({"fields": [{"key": "channel", "value": "stall", "scope": "record"}]}),
        json!({"status": "archived"}),
        json!({"follow": {"direction": "out"}, "prose": true}),
    ] {
        let mut args = json!({"subject": "topic:flea", "facts": true});
        for (key, value) in more.as_object().expect("arguments") {
            args[key] = value.clone();
        }
        let found = asked(&s, args).await;
        assert_eq!(
            ids(&found),
            ["decision:cabinets-oak", "topic:flea"],
            "{found}"
        );
        let decided = &found["objects"][0];
        assert_eq!(
            decided["facts"][0]["content"], "the cabinets are oak",
            "{more}: {found}"
        );
        assert!(decided.get("scoped_out").is_none(), "{more}: {found}");
        assert!(decided.get("prose").is_none(), "{more}: {found}");
    }
}

/// The history of a key reaches the things a walk reaches.
#[tokio::test]
async fn the_history_of_a_key_reaches_what_the_walk_reaches() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:marge", "Marge").await;
    made(&s, "thing:red-kite", None, json!({"color": "red"})).await;
    s.call(
        "update_entity",
        json!({"handle": "thing:red-kite", "sets": {"color": "green"}}),
    )
    .await;
    s.fact_about("person:marge", "flies the kite", "about", "thing:red-kite")
        .await;

    let found = asked(
        &s,
        json!({
            "subject": "person:marge", "history": "color", "follow": {"direction": "out"},
        }),
    )
    .await;
    let reached = &found["objects"][0]["connected"][0];
    assert_eq!(reached["id"], "thing:red-kite", "{found}");
    let values: Vec<_> = reached["history"]["writes"]
        .as_array()
        .expect("its writes")
        .iter()
        .map(|w| &w["value"])
        .collect();
    assert_eq!(values, ["red", "green"], "{found}");
}

/// A run owes nothing and waits for no review, so neither question keeps one.
#[tokio::test]
async fn a_run_is_never_owed_and_never_waits_for_a_review() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("mended the tarps").await;
    let all = asked(&s, json!({"kind": "session"})).await;
    assert_eq!(all["count"], 1, "the run is there to be kept: {all}");
    for question in [json!({"overdue": {}}), json!({"unreviewed": true})] {
        let mut args = question.clone();
        args["kind"] = json!("session");
        let found = asked(&s, args).await;
        assert_eq!(found["count"], 0, "{question}: {found}");
        assert_eq!(found["own_runs_excluded"], 1, "{question}: {found}");
    }
}

/// **A named thread that is owed answers as that thread**: its decisions lead it, as they do
/// when nobody asks what is owed.
#[tokio::test]
async fn a_named_thing_that_is_owed_answers_as_itself() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "topic:flea", None, json!({"decide_by": "2020-01-01"})).await;
    made(&s, "decision:cabinets-oak", Some("topic:flea"), json!({})).await;

    let found = asked(&s, json!({"subject": "topic:flea", "overdue": {}})).await;
    assert_eq!(
        ids(&found),
        ["decision:cabinets-oak", "topic:flea"],
        "{found}"
    );
    assert!(
        found["objects"][1]["overdue_by_days"]
            .as_i64()
            .is_some_and(|days| days > 0),
        "{found}"
    );
    assert_eq!(found["overdue_excluded"], 0, "{found}");

    let never = asked(
        &s,
        json!({"subject": "decision:cabinets-oak", "overdue": {}}),
    )
    .await;
    assert_eq!(never["count"], 0, "{never}");
}
