//! "Two runs read the same claim. The first corrected it. The second corrects it
//! from what it read."
//!
//! **An edit can say which revision it was made against.** A claim written once
//! is revision 1 and `recall` serves the count as `revision_count` from the
//! second write on. An edit naming a revision the claim has moved past is
//! refused with `retry`, names the revision now current and the read that
//! shows what changed, and writes nothing.
//!
//! **The negatives are what make the refusal mean something.** The edit naming
//! the revision now current lands, and so does an edit that names none.
//!
//! **The same refusal takes a thing for one run only.** An edit that sets a key
//! on the thing is a claim edit, so runs that send it against one revision of
//! one claim cannot all land.

use serde_json::json;

use super::dsl::Story;

/// **The second run's edit is refused, the claim keeps the first run's, and
/// the way through works.** Both runs hold the claim at revision 1. The first
/// lands against 1. The second, against 1, is refused naming revision 2. It
/// reads again and lands against 2.
#[tokio::test]
async fn the_second_of_two_runs_editing_from_the_same_read_is_refused() {
    let (story, first) = Story::begin_with_session("bot:gamma").await;
    first.add("person:kenny", "Kenny").await;
    let claim = first.guess("person:kenny", "wears an orange parka").await;
    let second = story.session_in("UTC", Some("new")).await;

    first
        .call(
            "update_fact",
            json!({
                "address": claim, "content": "wears a brown parka",
                "provenance": "inference", "expected_revision": 1,
            }),
        )
        .await;

    let refused = second
        .refused(
            "update_fact",
            json!({
                "address": claim, "content": "wears a blue parka",
                "provenance": "inference", "expected_revision": 1,
            }),
        )
        .await;
    refused
        .says("\"fix_by\":\"retry\"")
        .says("expected_revision: 2")
        .says("history_record");

    // Nothing was written: the claim holds the first run's edit, at revision 2.
    let read = second.recall("person:kenny").await;
    read.claim(&claim)
        .says("wears a brown parka")
        .never_says("wears a blue parka")
        .says("\"revision_count\":2");

    // **The way through.** Read again, then edit against the revision read.
    second
        .call(
            "update_fact",
            json!({
                "address": claim, "content": "wears a blue parka",
                "provenance": "inference", "expected_revision": 2,
            }),
        )
        .await;
    second
        .recall("person:kenny")
        .await
        .claim(&claim)
        .says("wears a blue parka")
        .says("\"revision_count\":3");

    // **An edit naming no revision lands as it always did.**
    second
        .call(
            "update_fact",
            json!({
                "address": claim, "content": "wears a red parka",
                "provenance": "inference",
            }),
        )
        .await;
    second
        .recall("person:kenny")
        .await
        .claim(&claim)
        .says("wears a red parka")
        .says("\"revision_count\":4");
}

/// **Four lines take one card in the same moment: one gets it.** Each sets
/// `line` to itself on the claim the card was stocked with, against revision 1.
/// One edit lands. The three others are refused with `retry` and write nothing,
/// and the card names the line that landed. A release is a later claim, and the
/// next take through the first claim still wins the key.
#[tokio::test]
async fn four_lines_taking_one_card_leave_one_line_on_it() {
    let (story, stocker) = Story::begin_with_session("bot:gamma").await;
    let lines = ["bot:alpha", "bot:epsilon", "bot:lambda", "bot:omega"];
    for line in lines {
        stocker.add(line, line).await;
    }
    stocker.add("work:sigma", "Sigma").await;
    let stocked = stocker
        .call(
            "capture",
            json!({
                "subject": "work:sigma", "content": "stocked",
                "sets": {"status": "next"},
            }),
        )
        .await
        .text_at("/address");

    let mut sessions = Vec::new();
    for line in lines {
        sessions.push(story.as_bot(line).await);
    }
    let take = |at: usize, revision: u32| {
        story.call_either(
            "update_fact",
            json!({
                "address": stocked, "sets": {"line": lines[at]},
                "expected_revision": revision, "sid": sessions[at].sid(),
            }),
        )
    };
    let (a, b, c, d) = tokio::join!(take(0, 1), take(1, 1), take(2, 1), take(3, 1));

    let answers = [a.0.json(), b.0.json(), c.0.json(), d.0.json()];
    let won: Vec<usize> = (0..4)
        .filter(|at| answers[*at]["success"] == true)
        .collect();
    assert_eq!(won.len(), 1, "one line takes the card: {answers:?}");
    for (at, answer) in answers.iter().enumerate() {
        if at != won[0] {
            assert_eq!(answer["refusal_code"], "StaleRevision", "{answer}");
            assert_eq!(answer["wrote"], false, "{answer}");
        }
    }
    let held = stocker
        .call("recall", json!({"subject": "work:sigma", "reship": true}))
        .await
        .text_at("/objects/0/fields/line");
    assert_eq!(held, lines[won[0]], "the card names the line that landed");

    // **A release is a later claim; the next take still wins the key.**
    stocker
        .call(
            "capture",
            json!({
                "subject": "work:sigma", "content": "released",
                "sets": {"line": "", "status": "waiting"},
            }),
        )
        .await;
    let next = (won[0] + 1) % 4;
    let (taken, _) = take(next, 2).await;
    assert_eq!(taken.json()["success"], true, "{}", taken.raw());
    let held = stocker
        .call("recall", json!({"subject": "work:sigma", "reship": true}))
        .await
        .text_at("/objects/0/fields/line");
    assert_eq!(held, lines[next], "the second take holds the card");
    // The take sent `line` alone, so the first claim's older `status` does
    // not come back over the later one.
    let status = stocker
        .call("recall", json!({"subject": "work:sigma", "reship": true}))
        .await
        .text_at("/objects/0/fields/status");
    assert_eq!(status, "waiting", "a key the take did not send stays");
}
