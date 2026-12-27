//! **This file is a contract, not a story.** It pins blocks and narrowings that
//! `recall` serves when a call combines arguments: a named thing beside a
//! question about many things, a walk beside a history, and a question about
//! runs beside a question about what is owed or unreviewed. Each case asserts
//! first that the answer holds something, so an absence is never read off an
//! empty answer.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// Makes a thing with keys on it, under a parent when one is named.
async fn made(s: &Session, handle: &str, parent: Option<&str>, sets: Value) {
    let (kind, slug) = handle.split_once(':').expect("a handle is kind:slug");
    let mut args = json!({"kind": kind, "handle": slug, "name": slug,
                          "source": "user-named", "sets": sets});
    match parent {
        Some(parent) => args["parent"] = json!(parent),
        None => args["root"] = json!(true),
    }
    s.call("add_entity", args).await;
}

/// Writes one claim and hands back its address.
async fn claimed(s: &Session, mut claim: Value) -> String {
    claim["provenance"] = json!("testimony");
    s.call("capture", claim).await.field("address")
}

/// The object of this handle in an answer.
fn object<'a>(answer: &'a Value, handle: &str) -> &'a Value {
    answer["objects"]
        .as_array()
        .and_then(|all| all.iter().find(|one| one["id"] == handle))
        .unwrap_or_else(|| panic!("{handle} is in the answer: {answer}"))
}

/// The addresses of the claims an object carries.
fn addresses(object: &Value) -> Vec<&str> {
    object["facts"]
        .as_array()
        .unwrap_or_else(|| panic!("the object carries its claims: {object}"))
        .iter()
        .filter_map(|fact| fact["address"].as_str())
        .collect()
}

/// **A read of one named thing answers `values`** for the key it asks about.
#[tokio::test]
async fn a_read_of_one_named_thing_counts_the_values_it_holds() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    made(&s, "thing:kappa", None, json!({"color": "red"})).await;

    let read = s
        .call(
            "recall",
            json!({"subject": "thing:kappa", "values": "color"}),
        )
        .await
        .json();

    assert_eq!(
        object(&read, "thing:kappa")["fields"]["color"],
        "red",
        "{read}"
    );
    assert_eq!(read["values"]["key"], "color", "{read}");
    assert_eq!(
        read["values"]["in_use"],
        json!([{"value": "red", "things": 1}]),
        "{read}"
    );
}

/// **The board of a project read down to one piece of its work still answers
/// `board`.** The view requires the project, and the subject names the piece.
#[tokio::test]
async fn a_board_read_of_one_piece_of_work_carries_the_board_block() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "alpha").await;
    made(
        &s,
        "work:kappa",
        Some("project:alpha"),
        json!({"status": "done"}),
    )
    .await;

    let read = s
        .call(
            "recall",
            json!({"subject": "work:kappa", "view": "board",
                   "inputs": {"project": "project:alpha"}}),
        )
        .await
        .json();

    assert_eq!(
        object(&read, "work:kappa")["fields"]["status"],
        "done",
        "{read}"
    );
    assert_eq!(read["board"]["done"], 1, "{read}");
    assert!(
        read["board"]["status_words"]
            .as_array()
            .is_some_and(|words| words.contains(&json!("done"))),
        "{read}"
    );
}

/// **A record filter narrows the claims of the thread and not those of its
/// standing decisions.** The thread's `scoped_out` shows the filter applied.
#[tokio::test]
async fn a_record_filter_on_a_thread_leaves_its_standing_decisions_whole() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thread:alpha", "alpha").await;
    s.add_under("thread:alpha", "decision:kappa", "kappa").await;
    let decided = s.fact("decision:kappa", "the choice is omega").await;
    let marked = claimed(
        &s,
        json!({"subject": "thread:alpha", "content": "a first finding",
               "fields": {"visit": "home"}}),
    )
    .await;
    s.fact("thread:alpha", "a second finding").await;

    let read = s
        .call(
            "recall",
            json!({"subject": "thread:alpha", "facts": true,
                   "fields": [{"key": "visit", "value": "home", "scope": "record"}]}),
        )
        .await
        .json();

    let thread = object(&read, "thread:alpha");
    assert_eq!(addresses(thread), [marked.as_str()], "{read}");
    assert!(thread.get("scoped_out").is_some(), "{read}");
    let decision = object(&read, "decision:kappa");
    assert_eq!(decision["standing_decision_of"], "thread:alpha", "{read}");
    assert_eq!(addresses(decision), [decided.as_str()], "{read}");
}

/// **A walk asked for a key's history carries it on what it reaches**, as on the
/// thing it starts from.
#[tokio::test]
async fn a_history_asked_beside_a_walk_is_on_the_reached_things_too() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:omega", "omega").await;
    s.add("work:kappa", "kappa").await;
    for (work, sets) in [
        ("work:omega", json!({"status": "now"})),
        (
            "work:kappa",
            json!({"status": "next", "depends_on": "work:omega"}),
        ),
    ] {
        claimed(
            &s,
            json!({"subject": work, "content": "where it stands", "sets": sets}),
        )
        .await;
    }

    let read = s
        .call(
            "recall",
            json!({"subject": "work:kappa", "history": "status",
                   "follow": {"relation": "depends_on"}}),
        )
        .await
        .json();

    let root = object(&read, "work:kappa");
    assert_eq!(root["history"]["key"], "status", "{read}");
    let reached = &root["connected"][0];
    assert_eq!(reached["id"], "work:omega", "{read}");
    assert_eq!(reached["history"]["key"], "status", "{read}");
    assert!(
        reached["history"]["writes"]
            .as_array()
            .is_some_and(|writes| !writes.is_empty()),
        "{read}"
    );
}

/// **A read by parent alone works the plan of a list out.** Only a browse of a
/// kind answers with the pointer to it.
#[tokio::test]
async fn a_read_by_parent_alone_serves_the_plan_of_a_list_that_covers_a_period() {
    let story = Story::begin_pretending_it_is("bot:otto", "2026-10-21").await;
    let s = story.session().await;
    s.add("thing:alpha", "alpha").await;
    made(
        &s,
        "list:kappa",
        Some("thing:alpha"),
        json!({"tick": "sink", "covers": "2026-W43"}),
    )
    .await;
    made(
        &s,
        "work:lambda",
        None,
        json!({"status": "next", "decide_by": "2026-10-22"}),
    )
    .await;

    let read = s
        .call("recall", json!({"parent": "thing:alpha"}))
        .await
        .json();

    let plan = &object(&read, "list:kappa")["plan"];
    assert_eq!(plan["covers"], "2026-W43", "{read}");
    assert_eq!(plan["due"][0]["handle"], "work:lambda", "{read}");
    assert!(plan.get("how_to_read").is_none(), "{read}");
}

/// A run that has written, its handle, and proof that a browse of runs holds it.
async fn a_run_that_is_browsed() -> (Story, Session, String) {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.call("journal", json!({"entry": "alpha", "focus": "kappa"}))
        .await;
    let run = format!("session:{}", s.run());
    let browsed = s.call("recall", json!({"kind": "session"})).await.json();
    object(&browsed, &run);
    (story, s, run)
}

/// **A run carries no due day, so an overdue question keeps none of them** and
/// says which day it asked about.
#[tokio::test]
async fn an_overdue_question_about_runs_leaves_out_the_runs_that_owe_nothing() {
    let (_story, s, run) = a_run_that_is_browsed().await;

    let read = s
        .call("recall", json!({"kind": "session", "overdue": {}}))
        .await
        .json();

    assert_eq!(read["objects"], json!([]), "{run} owes nothing: {read}");
    assert!(read["overdue_as_of"].is_string(), "{read}");
    assert!(
        read["overdue_excluded"].as_u64().is_some_and(|n| n >= 1),
        "{read}"
    );
}

/// **A run is not a thing defrag reviews**, so the review queue keeps none.
#[tokio::test]
async fn the_review_queue_holds_no_run() {
    let (_story, s, run) = a_run_that_is_browsed().await;

    let read = s
        .call("recall", json!({"kind": "session", "unreviewed": true}))
        .await
        .json();

    assert_eq!(
        read["objects"],
        json!([]),
        "{run} is not waiting for a review: {read}"
    );
}
