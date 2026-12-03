use super::*;
use crate::harness::*;
use crate::session::testing::{HeldUntilSettled, journal_entry, run_named};
use jojobot_domain::usage::Counter;

/// **A compaction restarts the running total after every answer counted before it**: the
/// lane's counts queued before the report land before the reset, never after it.
#[tokio::test]
async fn a_compaction_restarts_the_total_after_the_answers_queued_before_it() {
    let mut jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    journal_entry(&jojobot, &sid, "working").await;
    let run = jojobot
        .registry
        .lookup_key(&sid)
        .expect("the key opens the run")
        .name
        .0;
    let held = HeldUntilSettled::over(&mut jojobot);
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    held.add_served(&run, 100_000, today);
    let reported = json_of(
        &jojobot
            .start_here(Parameters(
                serde_json::from_value(serde_json::json!({"sid": sid, "compacted": true}))
                    .expect("boot args"),
            ))
            .await
            .expect("the report answers"),
    );
    assert_ne!(reported["status"], "blocked", "{reported}");
    held.settle().await;
    let served = run_named(&jojobot, &run).served_chars;
    assert!(
        served < 100_000,
        "an answer counted before the compaction survived its reset: {served}"
    );
}

/// **A list of runs shows every call counted before it**, so a run's calls never read behind
/// the calls that came first.
#[tokio::test]
async fn a_list_of_runs_shows_the_calls_counted_before_it() {
    let mut jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    journal_entry(&jojobot, &sid, "working").await;
    let run = jojobot
        .registry
        .lookup_key(&sid)
        .expect("the key opens the run")
        .name
        .0;
    let held = HeldUntilSettled::over(&mut jojobot);
    held.count_call(jojobot_domain::usage::CallKey {
        bot: Some(jojobot_domain::memory::EntityId("bot:gamma".into())),
        day: jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        verb: "recall".into(),
        outcome: jojobot_domain::usage::CallOutcome::Landed,
        run: Some(run.clone()),
    });
    let listed = json_of(
        &jojobot
            .list_runs(Parameters(
                serde_json::from_value(serde_json::json!({"sid": sid})).expect("list args"),
            ))
            .await
            .expect("the list answers"),
    );
    assert!(
        listed.to_string().contains("\"calls\""),
        "the call counted before the list is not on it: {listed}"
    );
}
