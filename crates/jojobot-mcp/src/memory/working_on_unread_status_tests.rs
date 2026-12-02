//! **A write that moves owned work to a status word of the instance's own, while the instance's
//! record cannot be read, lands and leaves `working_on` as it was, and the receipt says the
//! fill was not worked out.** Whether the word means `now` is not known, so the bot is not
//! pointed at the work, and the answer does not let that pass for a decision.

use super::testing::*;
use super::*;
use crate::harness::*;
use jojobot_domain::memory::MemoryError;

/// What the bot holds under `working_on`, or none.
async fn working_on(jojobot: &Jojobot) -> Option<String> {
    fields_of(jojobot, "bot:otto").await["working_on"]
        .as_str()
        .map(str::to_string)
}

/// A handler over the same world whose read of the instance's fields fails.
fn blind_to_the_instance(healthy: &Jojobot) -> Jojobot {
    healthy
        .clone()
        .with_reads(healthy.reads.clone().with_subject_fault(|read, handle| {
            if read == "fields" && handle == "topic:instance" {
                Err(MemoryError::Store("the instance cannot be read".into()))
            } else {
                Ok(())
            }
        }))
}

/// **The capture lands, `working_on` stays unfilled, and the receipt names the fill.** The
/// healthy handler, over the same world, fills `working_on` for the same word, so the note is
/// the failed read's and nothing a status word always gets.
#[tokio::test]
async fn a_status_word_that_cannot_be_read_leaves_working_on_unfilled_and_says_so() {
    let healthy = handler();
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
        CaptureArgs {
            sets: Some(
                [("status_word/going".to_string(), "now".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("topic:instance", "the instance names a status word")
        },
    )
    .await;
    for work in ["work:phi", "work:kappa"] {
        capture_ok(
            &healthy,
            CaptureArgs {
                provenance: Some("testimony".into()),
                sets: Some(
                    [
                        ("owner".to_string(), "bot:otto".to_string()),
                        ("status".to_string(), "next".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
                ..capture_args(work, "own it")
            },
        )
        .await;
    }
    assert_eq!(working_on(&healthy).await, None);

    let blind = blind_to_the_instance(&healthy);
    let landed = capture_ok(
        &blind,
        CaptureArgs {
            sid: Some(TEST_SID.into()),
            sets: Some(
                [("status".to_string(), "going".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "started")
        },
    )
    .await;
    assert_eq!(
        fields_of(&healthy, "work:phi").await["status"],
        "going",
        "the write landed"
    );
    assert_eq!(
        working_on(&healthy).await,
        None,
        "the bot is not pointed at work whose status could not be read as now"
    );
    assert!(
        left_unworked(&landed).contains(&"working_on_fill".to_string()),
        "the receipt names the fill it left unworked: {landed}"
    );

    let filled = capture_ok(
        &healthy,
        CaptureArgs {
            sid: Some(TEST_SID.into()),
            sets: Some(
                [("status".to_string(), "going".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:kappa", "started too")
        },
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
    let healthy = handler();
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
        CaptureArgs {
            provenance: Some("testimony".into()),
            sets: Some(
                [
                    ("owner".to_string(), "bot:otto".to_string()),
                    ("status".to_string(), "next".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args("work:phi", "own it")
        },
    )
    .await;
    assert_eq!(working_on(&healthy).await, None);

    let blind = blind_to_the_instance(&healthy);
    let landed = capture_ok(
        &blind,
        CaptureArgs {
            sid: Some(TEST_SID.into()),
            sets: Some(
                [("status".to_string(), "now".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:phi", "started")
        },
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
