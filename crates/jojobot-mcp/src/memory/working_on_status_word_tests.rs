//! **A status word of the instance's own that means `now` points the bot that owns the work at
//! it**, over a damaged instance record as over a whole one: the record reads as itself.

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
    capture_ok(
        &healthy,
        with_args(
            capture_args("topic:instance", "the instance names a status word"),
            json!({"sets": {"status_word/going": "now"}}),
        ),
    )
    .await;
    capture_ok(
        &healthy,
        with_args(
            capture_args("work:phi", "own it"),
            json!({"provenance": "testimony","sets": {"owner": "bot:otto", "status": "next"}}),
        ),
    )
    .await;
    (healthy, world)
}

#[tokio::test]
async fn a_status_word_of_a_damaged_instance_record_points_the_owner_at_the_work() {
    let (healthy, world) = owned_work_in_status_map().await;
    assert_eq!(working_on(&healthy).await, None);

    world.damage_the_merge_chain_of("topic:instance");
    let started = with_args(
        capture_args("work:phi", "started"),
        json!({"sid": TEST_SID,"sets": {"status": "going"}}),
    );
    capture_ok(&healthy, started).await;
    assert_eq!(fields_of(&healthy, "work:phi").await["status"], "going");
    assert_eq!(working_on(&healthy).await.as_deref(), Some("work:phi"));
}
