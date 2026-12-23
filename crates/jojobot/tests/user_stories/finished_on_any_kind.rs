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

    s.add_over_the_screen("work:delta", "delta").await;
    s.call("capture", json!({"subject": "work:delta", "content": "ready", "provenance": "testimony", "sets": {"status": "next"}})).await;

    let before = s.call("recall", json!({"view": "ready"})).await;
    assert_eq!(before.ids(), ["work:delta"], "{}", before.raw());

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
    assert_eq!(
        after.ids(),
        ["work:alpha", "work:beta", "work:delta"],
        "{}",
        after.raw()
    );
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
