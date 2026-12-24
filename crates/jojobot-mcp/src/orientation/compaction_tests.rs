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
    held.add_served(&run, 100_000, jojobot_domain::usage::CountDay::Known(today));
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

/// Count reads show the last flush while newer calls remain queued.
#[tokio::test]
async fn count_reads_show_the_last_flush_without_settling_pending_calls() {
    let mut jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    journal_entry(&jojobot, &sid, "working").await;
    let run = jojobot.registry.lookup_key(&sid).unwrap().name.0;
    let held = HeldUntilSettled::over(&mut jojobot);
    let day =
        jojobot_domain::usage::CountDay::Known(jojobot.clock().today_in(&jiff::tz::TimeZone::UTC));
    let key = jojobot_domain::usage::Call {
        bot: Some(jojobot_domain::memory::EntityId("bot:gamma".into())),
        verb: "capture".into(),
        outcome: jojobot_domain::usage::CallOutcome::Landed,
        run: Some(run.clone()),
    };
    held.count_call(key.clone(), day);
    held.settle().await;
    held.count_call(key, day);
    for expected in [1, 2] {
        if expected == 2 {
            held.settle().await;
        }
        let listed = json_of(
            &jojobot
                .list_runs(Parameters(
                    serde_json::from_value(serde_json::json!({"sid": sid})).unwrap(),
                ))
                .await
                .unwrap(),
        );
        assert_eq!(listed["runs"][0]["calls"], expected, "{listed}");
        let recalled = json_of(
            &jojobot
                .recall(Parameters(crate::memory::recall::RecallArgs {
                    subject: Some(format!("session:{}", run_named(&jojobot, &run).id.0)),
                    sid: Some(sid.clone()),
                    ..Default::default()
                }))
                .await
                .unwrap(),
        );
        assert_eq!(
            recalled["objects"][0]["fields"]["calls_capture"],
            expected.to_string(),
            "{recalled}"
        );
    }
}
