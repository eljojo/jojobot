//! "Yesterday's run wrote a status note. Today's run changes one word of it."
//!
//! **An inference rewritten by another run stays an inference when the rewrite
//! names no provenance.** The run before had no way to be the operator or a
//! system: its words were its own reading, and the new words are another run's
//! reading. Keeping the label says what is true, so the rewrite lands. **The
//! other two kinds still ask**: an observation names a system as the source, and
//! words that system never held cannot go on carrying its name; testimony is the
//! operator's and is not rewritten in place by another run at all.

use serde_json::json;

use super::dsl::Story;

/// **A later run rewrites an earlier run's inference and says nothing about
/// how it is known.** The words change, and the claim reads back as the
/// inference it was.
#[tokio::test]
async fn a_later_run_rewrites_an_earlier_runs_inference_and_it_stays_an_inference() {
    let (story, first) = Story::begin_with_session("bot:gamma").await;
    first.add("thing:handcart", "The Handcart").await;
    let note = first.guess("thing:handcart", "the wheel squeaks").await;
    first.wrap("wrote a note").await;

    let later = story.session_in("UTC", Some("new")).await;
    let rewritten = later
        .call(
            "update_fact",
            json!({"address": note, "content": "the wheel squeaks when loaded"}),
        )
        .await
        .json();
    assert_eq!(
        rewritten["provenance"], "inference",
        "an inference stays an inference: {rewritten}"
    );
    later
        .recall("thing:handcart")
        .await
        .claim(&note)
        .says("the wheel squeaks when loaded")
        .says("\"provenance\":\"inference\"");
}

/// **A receipt certifies the words that were checked.** A later run that
/// rewrites a settled inference with no receipt leaves it an inference and open
/// again; a rewrite that brings its own receipt leaves it settled.
#[tokio::test]
async fn a_later_runs_rewrite_reopens_a_settled_inference_unless_it_brings_a_receipt() {
    let (story, first) = Story::begin_with_session("bot:gamma").await;
    first.add("thing:handcart", "The Handcart").await;
    let note = first.guess("thing:handcart", "the wheel squeaks").await;
    first
        .settle_on_a_check(&note, "listened to the wheel")
        .await;
    first.wrap("wrote a note and checked it").await;

    let later = story.session_in("UTC", Some("new")).await;
    let reopened = later
        .call(
            "update_fact",
            json!({"address": note, "content": "the wheel squeaks when loaded"}),
        )
        .await
        .json();
    assert_eq!(reopened["provenance"], "inference", "{reopened}");
    assert_eq!(reopened["standing"], "open", "{reopened}");
}

/// **A `null` in an edit is the same as a field left out, and an empty string is not.**
/// An edit that sends `details: null` keeps the details. An edit that sends `""` clears
/// them.
#[tokio::test]
async fn a_null_in_an_edit_keeps_what_an_empty_string_clears() {
    let (_story, run) = Story::begin_with_session("bot:gamma").await;
    run.add("thing:handcart", "The Handcart").await;
    let note = run
        .call(
            "capture",
            json!({
                "subject": "thing:handcart", "content": "the wheel squeaks",
                "details": "heard on the ramp",
            }),
        )
        .await
        .json()["address"]
        .as_str()
        .expect("an address")
        .to_string();

    run.call(
        "update_fact",
        json!({"address": note, "content": "the wheel squeaks when loaded", "details": null}),
    )
    .await;
    run.call(
        "recall",
        json!({"subject": "thing:handcart", "facts": true, "details": true, "reship": true}),
    )
    .await
    .claim(&note)
    .says("heard on the ramp");

    run.call("update_fact", json!({"address": note, "details": ""}))
        .await;
    run.call(
        "recall",
        json!({"subject": "thing:handcart", "facts": true, "details": true, "reship": true}),
    )
    .await
    .claim(&note)
    .says("the wheel squeaks when loaded")
    .never_says("heard on the ramp");
}

/// **The moment a claim came in is the server's alone.** A capture that sends it is
/// refused whole, and the claim it carried is not written.
#[tokio::test]
async fn a_capture_that_sends_the_moment_it_came_in_is_refused_and_writes_nothing() {
    let (_story, run) = Story::begin_with_session("bot:gamma").await;
    run.add("thing:handcart", "The Handcart").await;
    run.refused(
        "capture",
        json!({
            "subject": "thing:handcart", "content": "painted vermilion",
            "inserted_at": "2020-01-01T00:00:00Z",
        }),
    )
    .await
    .says("inserted_at");
    run.recall("thing:handcart").await.never_says("vermilion");
}
