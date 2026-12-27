//! What the ready view answers today when the one work asked for is named by a handle that is
//! not its present one.

use super::*;
use crate::harness::with_args;
use serde_json::json;

async fn asked(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
    recall_json(
        jojobot,
        with_args(
            recall_args("unused"),
            json!({"view": "ready","subject": subject,"facts": null,"sid": writing_as(jojobot)}),
        ),
    )
    .await
}

async fn wrote(jojobot: &Jojobot, tool: &str, args: serde_json::Value) {
    let answer = json_of(&jojobot.call(tool, args).await.expect("the call answers"));
    assert_ne!(answer["status"], "blocked", "{answer}");
}

/// `work:sigma`, number 32 of `topic:lambda`, waits on `work:omega`, which is not finished.
async fn blocked_work(jojobot: &Jojobot) {
    ensure(jojobot, "topic:lambda").await;
    wrote(
        jojobot,
        "capture",
        with_args(
            capture_args("topic:lambda", "numbers what it holds"),
            json!({"sets": {"numbers_by": "number"},"sid": writing_as(jojobot)}),
        ),
    )
    .await;
    work_with(jojobot, "work:omega", &[("status", "next")]).await;
    wrote(
        jojobot,
        "add_entity",
        with_args(
            add_args("work", "sigma", "sigma"),
            json!({"parent": "topic:lambda",
                   "sets": {"status": "next","depends_on": "work:omega"},
                   "sid": writing_as(jojobot)}),
        ),
    )
    .await;
    wrote(
        jojobot,
        "capture",
        with_args(
            capture_args("work:sigma", "is the thirty-second"),
            json!({"sets": {"number": "32"},"sid": writing_as(jojobot)}),
        ),
    )
    .await;
}

/// The present name serves the work, its blocker and the picture of what it needs.
fn assert_shown(answer: &serde_json::Value, handle: &str) {
    assert_eq!(answer["count"], 1, "{answer}");
    let work = &answer["objects"][0];
    assert_eq!(work["id"], handle, "{answer}");
    assert_eq!(work["ready"], false, "{answer}");
    assert!(answer["dependencies"].is_object(), "{answer}");
    assert_eq!(answer["dependencies"]["root"], handle, "{answer}");
}

/// **An old name is answered with the work under the name it has today.**
#[tokio::test]
async fn the_ready_view_asked_by_an_old_name_shows_the_blocked_work() {
    let jojobot = crate::harness::handler_shipped();
    blocked_work(&jojobot).await;
    wrote(
        &jojobot,
        "rename_entity",
        json!({"handle": "work:sigma","to": "work:upsilon","sid": writing_as(&jojobot)}),
    )
    .await;

    assert_shown(&asked(&jojobot, "work:upsilon").await, "work:upsilon");
    assert_shown(&asked(&jojobot, "work:sigma").await, "work:upsilon");
}

/// **A number is answered with the work it stands for.**
#[tokio::test]
async fn the_ready_view_asked_by_a_number_shows_the_blocked_work() {
    let jojobot = crate::harness::handler_shipped();
    blocked_work(&jojobot).await;

    assert_shown(&asked(&jojobot, "work:sigma").await, "work:sigma");
    assert_shown(&asked(&jojobot, "topic:lambda/32").await, "work:sigma");
}

/// **A folded work says it was merged, and no longer whether it is ready.**
#[tokio::test]
async fn a_folded_work_says_merged_and_not_whether_it_is_ready() {
    let jojobot = crate::harness::handler_shipped();
    blocked_work(&jojobot).await;
    work_with(&jojobot, "work:tau", &[("status", "next")]).await;
    wrote(
        &jojobot,
        "merge_entities",
        json!({"duplicate": "work:tau","survivor": "work:sigma","sid": writing_as(&jojobot)}),
    )
    .await;

    assert_shown(&asked(&jojobot, "work:sigma").await, "work:sigma");
    let folded = asked(&jojobot, "work:tau").await;
    assert_eq!(folded["objects"][0]["status"], "merged", "{folded}");
    assert!(folded["objects"][0]["ready"].is_null(), "{folded}");
}
