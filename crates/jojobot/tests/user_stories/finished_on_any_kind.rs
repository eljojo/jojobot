//! "Can the wrench go back before I start on the shed?"
//!
//! A piece of work depends on a promise, on a project, and on a person. A
//! promise that is kept and a project that is done both finish what waited on
//! them. A person never finishes, and the write that names one says so and says
//! where waiting on a person is written.

use serde_json::json;

use super::dsl::{Session, Story};

async fn work_depending_on(s: &Session, slug: &str, depends_on: &str) -> super::dsl::Answer {
    s.call(
        "add_entity",
        json!({"kind": "work", "handle": slug, "name": slug,
               "source": "user-named", "sets": {"status": "next", "depends_on": depends_on}}),
    )
    .await
}

#[tokio::test]
async fn a_kept_promise_and_a_done_project_finish_what_waited_on_them() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("person:homer", "Homer").await;
    s.add("project:atlas", "Atlas").await;
    s.add_under(
        "person:homer",
        "promise:return-the-wrench",
        "Return the wrench",
    )
    .await;
    s.event_with(
        "promise:return-the-wrench",
        "has to go back",
        json!({"promised_by": "2026-12-01"}),
        &[],
    )
    .await;
    work_depending_on(&s, "alpha", "promise:return-the-wrench").await;
    work_depending_on(&s, "beta", "project:atlas").await;

    let before = s.call("recall", json!({"view": "ready"})).await;
    assert!(before.ids().is_empty(), "{}", before.raw());

    s.event_with(
        "promise:return-the-wrench",
        "gave it back",
        json!({"ended": "delivered"}),
        &[],
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "project:atlas", "content": "done",
               "provenance": "testimony", "sets": {"status": "done"}}),
    )
    .await;
    let after = s.call("recall", json!({"view": "ready"})).await;
    assert_eq!(after.ids(), ["work:alpha", "work:beta"], "{}", after.raw());
}

#[tokio::test]
async fn a_dependency_on_a_person_lands_and_the_receipt_says_it_can_never_finish() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("person:homer", "Homer").await;
    let receipt = work_depending_on(&s, "alpha", "person:homer").await;
    assert!(
        receipt.json()["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("person:homer") && hint.contains("waiting_on")),
        "{}",
        receipt.raw()
    );
    let why = s
        .call("recall", json!({"view": "ready", "subject": "work:alpha"}))
        .await;
    assert_eq!(
        why.json()["objects"][0]["blocked_by"],
        json!([{"blocker": "dependency", "handle": "person:homer", "why": "never"}]),
        "{}",
        why.raw()
    );
    let stored = s
        .call("recall", json!({"subject": "work:alpha", "reship": true}))
        .await;
    assert!(stored.raw().contains("person:homer"), "{}", stored.raw());
}

/// "Can the second phase of the shed start?" A project depends on another
/// project, and the ready view asked of projects answers by the same key.
#[tokio::test]
async fn a_project_depending_on_a_project_answers_the_ready_view() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    let project = |slug: &str, sets: serde_json::Value| {
        json!({"kind": "project", "handle": slug, "name": slug,
               "source": "user-named", "root": true, "sets": sets})
    };
    s.call("add_entity", project("atlas", json!({"status": "done"})))
        .await;
    s.call("add_entity", project("the-barn", json!({"status": "now"})))
        .await;
    s.call(
        "add_entity",
        project(
            "kitchen-floor",
            json!({"status": "next", "depends_on": "project:atlas"}),
        ),
    )
    .await;
    s.call(
        "add_entity",
        project(
            "the-shed",
            json!({"status": "next", "depends_on": "project:the-barn"}),
        ),
    )
    .await;
    let ready = s
        .call("recall", json!({"view": "ready", "kind": "project"}))
        .await;
    assert_eq!(
        ready.ids(),
        ["project:kitchen-floor", "project:the-barn"],
        "{}",
        ready.raw()
    );
    let why = s
        .call(
            "recall",
            json!({"view": "ready", "subject": "project:the-shed"}),
        )
        .await;
    assert_eq!(
        why.json()["objects"][0]["blocked_by"],
        json!([{"blocker": "dependency", "handle": "project:the-barn",
                "why": "unfinished"}]),
        "{}",
        why.raw()
    );
}

/// "I said I would finish the shed door; I wrote that it ended. Is it done?" Work
/// is finished by its status alone: an ending word on it changes nothing. The
/// board says not finished, the work stays ready and what waited on it stays
/// blocked until its status says done.
#[tokio::test]
async fn work_holding_an_ending_word_stays_open_until_its_status_is_done() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.add("project:the-shed", "The shed").await;
    let piece = |slug: &str, sets: serde_json::Value| {
        json!({"kind": "work", "handle": slug, "name": slug, "parent": "project:the-shed",
               "source": "user-named", "sets": sets})
    };
    s.call(
        "add_entity",
        piece("phi", json!({"status": "now", "promised_by": "2026-12-01"})),
    )
    .await;
    s.call(
        "add_entity",
        piece("sigma", json!({"status": "next", "depends_on": "work:phi"})),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "work:phi", "content": "said it ended",
               "provenance": "testimony", "sets": {"ended": "kept"}}),
    )
    .await;
    let board = s
        .call(
            "recall",
            json!({"view": "board", "inputs": {"project": "project:the-shed"}}),
        )
        .await;
    let finished_of = |board: &super::dsl::Answer, id: &str| {
        board.json()["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .find(|o| o["id"] == id)
            .expect("on the board")["finished"]
            .clone()
    };
    assert_eq!(finished_of(&board, "work:phi"), false, "{}", board.raw());
    let phi = s
        .call("recall", json!({"view": "ready", "subject": "work:phi"}))
        .await;
    assert_eq!(phi.json()["objects"][0]["ready"], true, "{}", phi.raw());
    let sigma = s
        .call("recall", json!({"view": "ready", "subject": "work:sigma"}))
        .await;
    assert_eq!(
        sigma.json()["objects"][0]["ready"],
        false,
        "{}",
        sigma.raw()
    );
    s.call(
        "capture",
        json!({"subject": "work:phi", "content": "done", "provenance": "testimony",
               "sets": {"status": "done"}}),
    )
    .await;
    let freed = s
        .call("recall", json!({"view": "ready", "subject": "work:sigma"}))
        .await;
    assert_eq!(freed.json()["objects"][0]["ready"], true, "{}", freed.raw());
}
