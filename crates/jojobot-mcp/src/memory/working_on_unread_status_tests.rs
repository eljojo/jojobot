//! **A write that moves owned work to a status word of the instance's own, while the instance's
//! record cannot be read, is refused and leaves `working_on` as it was.** Whether the word means
//! `now` is not known, so nothing is written on a guess.

use super::testing::*;
use super::*;
use crate::harness::with_args;
use crate::harness::*;
use serde_json::json;

/// What the bot holds under `working_on`, or none.
async fn working_on(jojobot: &Jojobot) -> Option<String> {
    fields_of(jojobot, "bot:otto").await["working_on"]
        .as_str()
        .map(str::to_string)
}

/// Owned work and the instance map it uses, before any State damage.
async fn owned_work_in_status_map() -> (Jojobot, Served) {
    let (healthy, world) = handler_staged();
    make_bot(&healthy, "otto").await;
    crate::session::testing::seed_run(
        &healthy,
        "otto",
        crate::harness::TEST_RUN,
        "the fixture run",
        jiff::Timestamp::now(),
    )
    .await;
    ensure(&healthy, "work:phi").await;
    ensure(&healthy, "work:kappa").await;
    capture_ok(
        &healthy,
        with_args(
            capture_args("topic:instance", "the instance names a status word"),
            json!({"sets": {"status_word/going": "now"}}),
        ),
    )
    .await;
    for work in ["work:phi", "work:kappa"] {
        capture_ok(
            &healthy,
            with_args(
                capture_args(work, "own it"),
                json!({"provenance": "testimony","sets": {"owner": "bot:otto", "status": "next"}}),
            ),
        )
        .await;
    }
    (healthy, world)
}

/// **The capture is refused, and `working_on` stays unfilled.** The healthy control, over the same
/// fixture, fills `working_on` for the same word.
#[tokio::test]
async fn a_status_word_that_cannot_be_read_refuses_the_write_and_points_no_bot() {
    let (healthy, world) = owned_work_in_status_map().await;
    assert_eq!(working_on(&healthy).await, None);

    world.damage_the_merge_chain_of("topic:instance");
    let started = with_args(
        capture_args("work:phi", "started"),
        json!({"sid": TEST_SID,"sets": {"status": "going"}}),
    );
    if let Ok(answered) = healthy.call("capture", started).await {
        assert_eq!(json_of(&answered)["wrote"], false, "{answered:?}");
    }
    assert_eq!(fields_of(&healthy, "work:phi").await["status"], "next");
    assert_eq!(working_on(&healthy).await, None);

    let (healthy, _) = owned_work_in_status_map().await;
    let filled = capture_ok(
        &healthy,
        with_args(
            capture_args("work:kappa", "started too"),
            json!({"sid": TEST_SID,"sets": {"status": "going"}}),
        ),
    )
    .await;
    assert_eq!(
        working_on(&healthy).await.as_deref(),
        Some("work:kappa"),
        "the same word over a readable instance fills working_on"
    );
    assert!(
        left_unworked(&filled).is_empty(),
        "a readable instance leaves nothing unworked: {filled}"
    );
}

/// **A shipped word means itself whatever the instance maps**, so the shipped `now` over the
/// same unreadable record fills `working_on` and says nothing was left unworked: a read that
/// cannot be made is not named for a step that needed none.
/// Judge PORT: an_instance_word_for_now_over_an_unreadable_instance_record_does_not_fill_working_on
/// (its shipped-word half; the instance-word half is the case above).
/// Sabotage: make the fill wait on the instance record for the shipped word too.
#[tokio::test]
async fn a_shipped_now_over_an_unreadable_instance_record_fills_working_on() {
    let (healthy, world) = handler_staged();
    ensure(&healthy, "topic:instance").await;
    make_bot(&healthy, "otto").await;
    crate::session::testing::seed_run(
        &healthy,
        "otto",
        crate::harness::TEST_RUN,
        "the fixture run",
        jiff::Timestamp::now(),
    )
    .await;
    ensure(&healthy, "work:phi").await;
    capture_ok(
        &healthy,
        with_args(
            capture_args("work:phi", "own it"),
            json!({"provenance": "testimony","sets": {"owner": "bot:otto", "status": "next"}}),
        ),
    )
    .await;
    assert_eq!(working_on(&healthy).await, None);

    world.damage_the_merge_chain_of("topic:instance");
    let landed = capture_ok(
        &healthy,
        with_args(
            capture_args("work:phi", "started"),
            json!({"sid": TEST_SID,"sets": {"status": "now"}}),
        ),
    )
    .await;
    assert_eq!(fields_of(&healthy, "work:phi").await["status"], "now");
    assert_eq!(
        working_on(&healthy).await.as_deref(),
        Some("work:phi"),
        "the shipped word means now whatever the instance maps"
    );
    assert!(
        left_unworked(&landed).is_empty(),
        "nothing was left unworked: {landed}"
    );
}

/// **A shipped word lands over an old word that the unread record explains**: a write is never
/// refused for what a word it replaces meant.
#[tokio::test]
async fn a_shipped_word_lands_over_an_unread_old_word() {
    let (healthy, world) = owned_work_in_status_map().await;
    let as_otto = |word: &str| {
        with_args(
            capture_args("work:phi", "moved"),
            json!({"sid": TEST_SID,"sets": {"status": word}}),
        )
    };
    capture_ok(&healthy, as_otto("going")).await;

    world.damage_the_merge_chain_of("topic:instance");
    capture_ok(&healthy, as_otto("done")).await;

    assert_eq!(fields_of(&healthy, "work:phi").await["status"], "done");
}
