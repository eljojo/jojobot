//! "Is there a spare pair of glasses? Put the answer on the glasses."
//!
//! When the operator asks for today's answer on the thing, the session writes
//! it, and a later read returns it dated today.

use serde_json::json;

use super::dsl::Story;

const TODAY: &str = "2026-11-08";

#[tokio::test]
async fn an_answer_asked_today_is_written_on_the_thing_and_read_back_dated_today() {
    let (story, setup) = Story::begin_with_session("bot:otto").await;
    setup.add("thing:glasses", "The glasses").await;
    setup
        .fact_on(
            "thing:glasses",
            "a spare pair is in the hall drawer",
            "2026-01-05",
        )
        .await;
    setup.wrap("the glasses written up").await;

    // ── the session reads the thing and finds January's answer ──────────────
    let today = story.session_on(TODAY, Some("new")).await;
    let before = today.recall("thing:glasses").await;
    before
        .says("\"recorded_at\":\"2026-01-05\"")
        .never_says(&format!("\"recorded_at\":\"{TODAY}\""));
    assert!(
        !before.teachings().is_empty(),
        "the first read of a claim carries its teachings"
    );

    // ── the operator asked for today's answer on the glasses: it writes it ──
    today
        .call(
            "capture",
            json!({
                "subject": "thing:glasses",
                "content": "a spare pair is in the hall drawer",
                "provenance": "testimony",
                "sets": {"spare": "hall drawer"},
            }),
        )
        .await;

    // ── and a later read returns today's answer. January's claim was served ─
    // ── already, so it comes back as its address alone. ──────────────────────
    let after = today.recall("thing:glasses").await;
    after
        .says(&format!("\"recorded_at\":\"{TODAY}\""))
        .says("thing:glasses#f1");
    assert!(
        after.teachings().is_empty(),
        "nothing is taught twice in one session: {:?}",
        after.teachings()
    );
}
