//! What a narrowed read still counts from the whole record, what a question refuses when a
//! record it needs cannot be read, and what the review pass drops without a count.

use super::*;
use crate::harness::{Served, seeded_registry, served, with_args, writing_as_bot};
use serde_json::json;

/// The answer of one call, or `None` when the call itself failed.
async fn answered(jojobot: &Jojobot, args: serde_json::Value) -> Option<serde_json::Value> {
    jojobot
        .call("recall", args)
        .await
        .ok()
        .map(|result| json_of(&result))
}

/// The question was not answered: the call failed, or it came back blocked with no objects.
fn assert_declined(answer: &Option<serde_json::Value>) {
    if let Some(answer) = answer {
        assert_eq!(answer["status"], "blocked", "{answer}");
        assert!(answer.get("objects").is_none(), "{answer}");
    }
}

/// The shipped views over a world whose records a case can damage.
fn staged_shipped() -> (Jojobot, Served) {
    let served = Served::of(served(&crate::provisions()));
    let jojobot = Jojobot::new(
        crate::MemoryPorts {
            reads: served.reads.clone(),
            writes: served.writes.clone(),
            counting: served.counting.clone(),
        },
        seeded_registry(),
    );
    (jojobot, served)
}

#[tokio::test]
async fn a_status_filter_narrows_the_claims_and_the_room_still_counts_them() {
    let jojobot = handler();
    let bot = "bot:sigma";
    ensure(&jojobot, bot).await;
    ensure(&jojobot, "thing:the-couch").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args(bot, "capacity is one"),
            json!({"sets": {"thought_capacity": "1","thought_ages_after_runs": "2"}}),
        ),
    )
    .await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args(bot, "the couch needs a leg fixed"),
            json!({"sid": writing_as_bot(&jojobot, bot),"shape": "connection","object": "thing:the-couch"}),
        ),
    )
    .await;
    for run in ["rr00", "rr01"] {
        crate::session::testing::seed_run(
            &jojobot,
            "sigma",
            run,
            "working",
            jiff::Timestamp::now(),
        )
        .await;
    }

    let read = recall_json(
        &jojobot,
        with_args(recall_args(bot), json!({"status": "archived"})),
    )
    .await;
    let object = &read["objects"][0];
    assert_eq!(object["facts"], json!([]), "{read}");
    assert_eq!(object["room"]["aged_out"], 1, "{read}");
}

#[tokio::test]
async fn a_status_filter_leaves_a_lists_entries_as_they_are() {
    let jojobot = handler();
    ensure(&jojobot, "list:homer-chores").await;
    for step in ["sweep the shed", "oil the gate"] {
        capture_ok(&jojobot, capture_args("list:homer-chores", step)).await;
    }

    let read = recall_json(
        &jojobot,
        with_args(
            recall_args("list:homer-chores"),
            json!({"status": "archived"}),
        ),
    )
    .await;
    let object = &read["objects"][0];
    assert_eq!(object["facts"], json!([]), "{read}");
    assert_eq!(
        object["entries"].as_array().map(Vec::len),
        Some(2),
        "{read}"
    );
}

/// `work:sigma` waits on `work:omega`.
async fn waiting_work(jojobot: &Jojobot) {
    work_with(jojobot, "work:omega", &[("status", "next")]).await;
    work_with(
        jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:omega")],
    )
    .await;
}

fn ready_ask(jojobot: &Jojobot) -> serde_json::Value {
    with_args(
        recall_args("unused"),
        json!({"view": "ready","subject": null,"facts": null,"sid": writing_as(jojobot)}),
    )
}

/// The ready view about `work:sigma` alone, so that what it waits on is read as a dependency
/// and is not one of the selected objects.
fn one_work(jojobot: &Jojobot) -> serde_json::Value {
    with_args(ready_ask(jojobot), json!({"subject": "work:sigma"}))
}

#[tokio::test]
async fn a_dependency_that_cannot_be_read_names_the_work_that_waits_on_it() {
    let (jojobot, served) = staged_shipped();
    waiting_work(&jojobot).await;
    let whole = answered(&jojobot, one_work(&jojobot)).await;
    assert!(
        whole.as_ref().is_some_and(|a| a["objects"].is_array()),
        "{whole:?}"
    );

    served.damage_the_merge_chain_of("work:omega");
    let answer = answered(&jojobot, one_work(&jojobot))
        .await
        .expect("the question is answered");
    assert_eq!(answer["count"], 0, "{answer}");
    assert_eq!(answer["unreadable"][0]["handle"], "work:sigma", "{answer}");
    assert!(
        answer["unreadable"].to_string().contains("work:omega"),
        "the damaged thing is named: {answer}"
    );
}

#[tokio::test]
async fn an_instance_record_that_cannot_be_read_empties_the_ready_answer_and_is_named() {
    let (jojobot, served) = staged_shipped();
    ensure(&jojobot, "topic:instance").await;
    waiting_work(&jojobot).await;
    let whole = answered(&jojobot, ready_ask(&jojobot)).await;
    assert!(
        whole.as_ref().is_some_and(|a| a["objects"].is_array()),
        "{whole:?}"
    );

    served.damage_the_merge_chain_of("topic:instance");
    let answer = answered(&jojobot, ready_ask(&jojobot))
        .await
        .expect("the question is answered");
    assert_eq!(answer["objects"], json!([]), "{answer}");
    assert_eq!(
        answer["unreadable"].as_array().map(Vec::len),
        Some(1),
        "{answer}"
    );
    assert_eq!(
        answer["unreadable"][0]["handle"], "topic:instance",
        "{answer}"
    );
}

#[tokio::test]
async fn the_review_pass_drops_a_reviewed_thing_and_counts_nothing() {
    let jojobot = crate::harness::handler_shipped();
    for slug in ["zeta", "epsilon"] {
        ensure(&jojobot, &format!("thing:{slug}")).await;
        capture_ok(
            &jojobot,
            capture_args(&format!("thing:{slug}"), "is painted green"),
        )
        .await;
    }
    capture_ok(
        &jojobot,
        with_args(
            capture_args("thing:zeta", "was looked over"),
            json!({"sid": writing_as_bot(&jojobot, "bot:defrag")}),
        ),
    )
    .await;

    let ask = |unreviewed: Option<bool>| {
        with_args(
            recall_args("unused"),
            json!({"subject": null,"kind": "thing","unreviewed": unreviewed,"sid": writing_as(&jojobot)}),
        )
    };
    let all = recall_json(&jojobot, ask(None)).await;
    assert_eq!(all["count"], 2, "{all}");
    let queue = recall_json(&jojobot, ask(Some(true))).await;
    assert_eq!(queue["count"], 1, "{queue}");
    assert_eq!(queue["objects"][0]["id"], "thing:epsilon", "{queue}");
    let keys = |answer: &serde_json::Value| {
        answer
            .as_object()
            .expect("an answer")
            .keys()
            .filter(|key| *key != "teaching")
            .cloned()
            .collect::<Vec<_>>()
    };
    let held = keys(&all);
    let added: Vec<_> = keys(&queue)
        .into_iter()
        .filter(|key| !held.contains(key))
        .collect();
    assert_eq!(added, Vec::<String>::new(), "{queue}");
    assert_eq!(queue["withheld"], 0, "{queue}");
}

#[tokio::test]
async fn a_history_of_no_changes_is_refused_for_a_thing_too() {
    let jojobot = handler();
    capture_ok(&jojobot, capture_args("person:alpha", "is painted green")).await;

    let thing = recall_json(
        &jojobot,
        with_args(
            recall_args("person:alpha"),
            json!({"history": "colour","history_most": 0}),
        ),
    )
    .await;
    assert_eq!(thing["status"], "blocked", "{thing}");
    assert_eq!(thing["refusal_code"], "InvalidQuery", "{thing}");
}

#[tokio::test]
async fn a_chart_that_cannot_be_read_is_named_beside_the_usage_question() {
    let (jojobot, served) = staged_shipped();
    ensure(&jojobot, "bot:alpha").await;
    ensure(&jojobot, "bot:sigma").await;
    ensure(&jojobot, "bot:assistant").await;
    capture_as(
        &jojobot,
        &writing_as_bot(&jojobot, "bot:assistant"),
        with_args(
            capture_args("bot:sigma", "answers to alpha"),
            json!({"sets": {"reports_to": "bot:alpha"}}),
        ),
    )
    .await;
    wrote_a_run(&jojobot, "bot:sigma").await;
    let ask = || {
        with_args(
            recall_args("unused"),
            json!({"view": "usage","subject": null,"facts": null,"sid": writing_as_bot(&jojobot, "bot:alpha")}),
        )
    };
    let whole = answered(&jojobot, ask()).await;
    assert!(
        whole.as_ref().is_some_and(|a| a["objects"].is_array()),
        "{whole:?}"
    );

    served.damage_the_merge_chain_of("bot:sigma");
    let damaged = answered(&jojobot, ask()).await.expect("an answer");
    assert_eq!(damaged["unreadable"][0]["handle"], "bot:sigma", "{damaged}");
    assert_eq!(damaged["unreadable"][0]["fix_by"], "person", "{damaged}");
    assert!(shown(&damaged).is_empty(), "{damaged}");
}

async fn wrote_a_run(jojobot: &Jojobot, bot: &str) {
    jojobot
        .call(
            "journal",
            json!({"entry": "starting work","sid": writing_as_bot(jojobot, bot)}),
        )
        .await
        .expect("journal ok");
}

/// The handles of an answer's objects.
fn shown(answer: &serde_json::Value) -> Vec<&str> {
    answer["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("objects: {answer}"))
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect()
}

/// A recall that asks the view `sigma` by name.
fn by_sigma(args: serde_json::Value) -> serde_json::Value {
    with_args(
        with_args(
            recall_args("unused"),
            json!({"view": "sigma","subject": null,"facts": null}),
        ),
        args,
    )
}

async fn set(jojobot: &Jojobot, handle: &str, sets: serde_json::Value) {
    capture_ok(
        jojobot,
        with_args(
            capture_args(handle, "set for a case"),
            json!({"sets": sets}),
        ),
    )
    .await;
}

#[tokio::test]
async fn a_views_where_still_applies_beside_the_callers_own_fields() {
    let jojobot = handler();
    declared_view(
        &jojobot,
        "sigma",
        &[("selects", "thing"), ("where", "color = red")],
    )
    .await;
    for (handle, color) in [("thing:alpha", "red"), ("thing:omega", "blue")] {
        set(&jojobot, handle, json!({"color": color,"size": "big"})).await;
    }

    let read = recall_json(
        &jojobot,
        by_sigma(json!({"fields": [{"key": "size","value": "big"}]})),
    )
    .await;
    assert_eq!(shown(&read), ["thing:alpha"], "{read}");
}

#[tokio::test]
async fn a_callers_where_runs_in_the_views_scope() {
    let jojobot = handler();
    declared_view(
        &jojobot,
        "sigma",
        &[("selects", "thing"), ("scope", "record")],
    )
    .await;
    set(
        &jojobot,
        "thing:alpha",
        json!({"color": "red","size": "big"}),
    )
    .await;
    set(&jojobot, "thing:omega", json!({"color": "red"})).await;
    set(&jojobot, "thing:omega", json!({"size": "big"})).await;

    let both = json!({"where": "color = red && size = big"});
    let read = recall_json(&jojobot, by_sigma(both.clone())).await;
    assert_eq!(shown(&read), ["thing:alpha"], "{read}");
    // The caller's own scope wins, and then what a thing holds answers.
    let held = recall_json(
        &jojobot,
        by_sigma(with_args(both, json!({"scope": "thing"}))),
    )
    .await;
    let mut held = shown(&held);
    held.sort_unstable();
    assert_eq!(held, ["thing:alpha", "thing:omega"]);
}

#[tokio::test]
async fn a_callers_where_runs_in_place_of_a_stored_where_that_does_not_read() {
    let (jojobot, served) = staged_shipped();
    declared_view(&jojobot, "sigma", &[("selects", "thing")]).await;
    set(&jojobot, "thing:alpha", json!({"color": "red"})).await;
    served.fields_past_the_guard("view:sigma", &[("where", "color =")]);

    let stored = answered(&jojobot, by_sigma(json!({}))).await;
    assert_declined(&stored);
    let own = recall_json(&jojobot, by_sigma(json!({"where": "color = red"}))).await;
    assert_eq!(shown(&own), ["thing:alpha"], "{own}");
}
