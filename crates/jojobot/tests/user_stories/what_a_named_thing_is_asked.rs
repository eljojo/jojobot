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

/// The decisions in front of a thread are in the answer, so what they hold is in use too.
#[tokio::test]
async fn a_named_thread_says_the_values_its_decisions_hold() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "topic:flea", None, json!({"color": "red"})).await;
    let wood = json!({"color": "blue"});
    made(&s, "decision:cabinets-oak", Some("topic:flea"), wood).await;

    let found = asked(&s, json!({"subject": "topic:flea", "values": "color"})).await;
    assert_eq!(found["values"]["distinct"], 2, "{found}");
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

/// **Where a value came from is said of the values that are shown.** What a bot was working on
/// goes with its session, and so does who said it.
#[tokio::test]
async fn the_source_of_a_value_that_is_hidden_is_hidden_with_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:sigma", "Hang the door").await;
    s.add("bot:gamma", "Gamma").await;
    s.call(
        "journal",
        json!({"entry": "picked it up", "working_on": "work:sigma"}),
    )
    .await;
    let reader = story.as_bot("bot:gamma").await;
    let live = asked(&reader, json!({"subject": "bot:otto", "backing": true})).await;
    assert!(
        live["objects"][0].to_string().contains("work:sigma"),
        "{live}"
    );

    s.wrap("the door hangs").await;
    let ended = asked(&reader, json!({"subject": "bot:otto", "backing": true})).await;
    let bot = &ended["objects"][0];
    assert!(bot["fields"].get("working_on").is_none(), "{ended}");
    assert!(bot["fields_backing"].get("working_on").is_none(), "{ended}");
}

/// **A thing folded into another has no later changes of its own.**
#[tokio::test]
async fn a_folded_thing_does_not_show_its_survivors_changes() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "thing:red-kite", None, json!({"color": "red"})).await;
    made(&s, "thing:blue-kite", None, json!({"color": "blue"})).await;
    s.merge_entities("thing:red-kite", "thing:blue-kite", "one kite", None)
        .await;
    s.call(
        "update_entity",
        json!({"handle": "thing:blue-kite", "sets": {"color": "green"}}),
    )
    .await;

    let found = asked(&s, json!({"subject": "thing:red-kite", "history": "color"})).await;
    assert!(!found.to_string().contains("green"), "{found}");
}

/// **What a work waits on is shown, or said to be left out**, however full its answer is.
#[tokio::test]
async fn what_a_work_waits_on_never_leaves_without_a_word() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let mut names = Vec::new();
    for n in 0..30 {
        let handle = format!("{}-{n:02}", "work:zeta");
        let name = format!(
            "Plank {n:02}, {}",
            "cut to the length of the long wall ".repeat(5)
        );
        made(&s, &handle, Some("bot:otto"), json!({"status": "next"})).await;
        s.call(
            "update_entity",
            json!({"handle": handle, "name": name.trim()}),
        )
        .await;
        names.push(handle);
    }
    let waits = json!({"status": "next", "depends_on": names.join(",")});
    made(&s, "work:sigma", None, waits).await;
    let mut filled = 0;
    for n in 0..60 {
        let part = json!({format!("plan_{n:02}"): "w".repeat(500)});
        let set = s
            .attempt(
                "update_entity",
                json!({"handle": "work:sigma", "sets": part}),
            )
            .await;
        if set["status"] == "blocked" {
            break;
        }
        filled += 500;
        let found = asked(&s, json!({"view": "ready", "subject": "work:sigma"})).await;
        assert!(
            found.get("dependencies").is_some(),
            "{filled} characters: {found}"
        );
    }
    assert!(filled > 15_000, "the work was filled: {filled}");
}

/// A decision that wrote the key too says so in front of the thread it belongs to.
#[tokio::test]
async fn the_history_of_a_key_is_asked_of_the_decisions_in_front_too() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "topic:flea", None, json!({"timber": "pine"})).await;
    made(
        &s,
        "decision:cabinets-oak",
        Some("topic:flea"),
        json!({"timber": "oak"}),
    )
    .await;

    let found = asked(&s, json!({"subject": "topic:flea", "history": "timber"})).await;
    assert_eq!(
        ids(&found),
        ["decision:cabinets-oak", "topic:flea"],
        "{found}"
    );
    for (at, value) in ["oak", "pine"].into_iter().enumerate() {
        let history = &found["objects"][at]["history"];
        assert_eq!(history["key"], "timber", "{found}");
        assert_eq!(history["writes"][0]["value"], value, "{found}");
    }
}

/// **A named run answers a question beside its name as a named thing does.** A run owes nothing,
/// is no work to start and waits for no review, the words of a day are said, and no kind or view beside the name
/// hides it.
#[tokio::test]
async fn a_named_run_answers_the_question_beside_its_name() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("mended the tarps").await;
    made(&s, "view:kites", None, json!({"kind": "thing"})).await;
    let runs = asked(&s, json!({"kind": "session"})).await;
    let run = runs["objects"][0]["id"]
        .as_str()
        .expect("the run")
        .to_string();

    let owed = asked(&s, json!({"subject": run, "overdue": {}})).await;
    assert_eq!(owed["count"], 0, "{owed}");
    assert_eq!(owed["overdue_excluded"], 1, "{owed}");
    assert_eq!(
        owed["overdue_excluded_because"]["reasons"]["no_schedule"]["count"], 1,
        "{owed}"
    );
    let ready = asked(&s, json!({"subject": run, "view": "ready"})).await;
    assert_eq!(
        (&ready["count"], &ready["ready_left_out"]["count"]),
        (&json!(0), &json!(1)),
        "{ready}"
    );
    let waits = asked(&s, json!({"subject": run, "unreviewed": true})).await;
    assert_eq!(waits["count"], 0, "{waits}");

    let near = json!({"day": "2020-01-01", "within_days": 5, "clock": "happened_at"});
    let near = asked(&s, json!({"subject": run, "near": near})).await;
    assert_eq!(ids(&near), [run.as_str()], "{near}");
    assert_eq!(near["near_day"], "2020-01-01", "{near}");
    assert_eq!(near["near_within_days"], 5, "{near}");
    assert_eq!(near["near_clock"], "happened_at", "{near}");
    assert_eq!(near["near_unplaced"], 0, "{near}");

    for more in [
        json!({"kind": "thing"}),
        json!({"view": "kites"}),
        json!({"roots": true}),
    ] {
        let mut args = more.clone();
        args["subject"] = json!(run);
        assert_eq!(ids(&asked(&s, args).await), [run.as_str()], "{more}");
    }
}

/// The page of a thing folded into another still says who needs it.
#[tokio::test]
async fn the_page_of_a_folded_thing_says_who_needs_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    for work in ["work:sigma", "work:kappa"] {
        made(&s, work, None, json!({})).await;
    }
    made(&s, "work:theta", None, json!({"depends_on": "work:sigma"})).await;
    s.call(
        "merge_entities",
        json!({"duplicate": "work:sigma", "survivor": "work:kappa"}),
    )
    .await;

    story
        .follow("/bot:otto/work:sigma/")
        .await
        .says("needed_by")
        .says("work:theta");
}
