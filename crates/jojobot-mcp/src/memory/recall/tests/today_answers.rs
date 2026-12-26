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
    work_with(
        jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:omega")],
    )
    .await;
    wrote(
        jojobot,
        "update_entity",
        json!({"handle": "work:sigma","parent": "topic:lambda","sid": writing_as(jojobot)}),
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
    assert!(work["dependencies"].is_object(), "{answer}");
}

/// The answer today for a handle that is not the present one: the blocked work is counted
/// and not shown, and no picture is served.
fn assert_left_out(answer: &serde_json::Value) {
    assert_eq!(answer["objects"], json!([]), "{answer}");
    assert_eq!(answer["ready_left_out"]["count"], 1, "{answer}");
    assert!(!answer.to_string().contains("\"dependencies\""), "{answer}");
}

/// **A wanted difference for card 10**: this answer becomes the one the present name gets.
#[tokio::test]
async fn the_ready_view_asked_by_an_old_name_counts_the_blocked_work_and_does_not_show_it() {
    let jojobot = crate::harness::handler_shipped();
    blocked_work(&jojobot).await;
    wrote(
        &jojobot,
        "rename_entity",
        json!({"handle": "work:sigma","to": "work:upsilon","sid": writing_as(&jojobot)}),
    )
    .await;

    assert_shown(&asked(&jojobot, "work:upsilon").await, "work:upsilon");
    assert_left_out(&asked(&jojobot, "work:sigma").await);
}

/// **A wanted difference for card 10**, as for an old name.
#[tokio::test]
async fn the_ready_view_asked_by_a_number_counts_the_blocked_work_and_does_not_show_it() {
    let jojobot = crate::harness::handler_shipped();
    blocked_work(&jojobot).await;

    assert_shown(&asked(&jojobot, "work:sigma").await, "work:sigma");
    assert_left_out(&asked(&jojobot, "topic:lambda/32").await);
}

/// A folded work reads as ready under its old handle while the work it was folded into is
/// blocked. Release 1 keeps this; `work:q-ready-follows-a-fold-and-apps-hear-one-view` mends it.
#[tokio::test]
async fn a_folded_work_says_ready_while_the_one_it_was_folded_into_is_blocked() {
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
    assert_eq!(folded["objects"][0]["ready"], true, "{folded}");
}
