//! "I asked something about my run that it will not do, or asked it late. What
//! is left of the run?"
//!
//! A report of a lost context is about one run and one bot, a focus is one
//! line, and a role is held only while its lease runs. Each story puts the
//! refused call beside the nearest call that lands.

use std::time::Duration;

use serde_json::{Value, json};

use super::dsl::{Answer, Session, Story};

async fn capture(who: &Session, content: &str) -> Answer {
    who.call(
        "capture",
        json!({"subject": "person:lisa", "content": content, "provenance": "testimony"}),
    )
    .await
}

#[tokio::test]
async fn a_focus_over_two_lines_writes_nothing() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    s.call(
        "journal",
        json!({"entry": "found the leak", "focus": "the damper"}),
    )
    .await;
    let read = json!({"subject": format!("session:{}", s.run()), "prose": true});
    let before = s.call("recall", read.clone()).await.json();

    s.refused(
        "journal",
        json!({"entry": "not kept", "focus": "the damper\nand the flue"}),
    )
    .await
    .says("\"wrote\":false");

    let after = s.call("recall", read).await.json();
    assert_eq!(after["objects"][0]["name"], "the damper", "{after}");
    assert_eq!(
        after["objects"][0]["prose"], before["objects"][0]["prose"],
        "{after}"
    );
}

#[tokio::test]
async fn a_report_that_names_another_bot_forgets_nothing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lisa", "Lisa").await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    let gamma = story.as_bot("bot:gamma").await;
    let taught = capture(&gamma, "orders the pie").await.teachings();
    assert!(!taught.is_empty(), "a first capture teaches");

    gamma
        .refused("start_here", json!({"compacted": true, "bot": "delta"}))
        .await
        .says("bot:gamma");
    let still = capture(&gamma, "orders the pie again").await;
    assert!(still.teachings().is_empty(), "{}", still.raw());

    // The positive beside it: the report that names its own bot forgets.
    gamma
        .call("start_here", json!({"compacted": true, "bot": "gamma"}))
        .await;
    assert_eq!(
        capture(&gamma, "orders the pie once more")
            .await
            .teachings(),
        taught
    );
}

#[tokio::test]
async fn a_report_with_an_answer_to_the_offer_beside_it_keeps_the_same_run() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.journal("opened the flue").await;

    let report = s
        .call(
            "start_here",
            json!({"compacted": true, "bot": "otto", "resume": "new"}),
        )
        .await
        .json();
    assert_eq!(report["session"]["run"], s.run(), "{report}");
    assert_eq!(report["session"]["sid"], s.sid(), "{report}");
}

#[tokio::test]
async fn a_report_by_bot_name_reaches_the_live_run_and_never_a_wrapped_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let by_name = json!({"compacted": true, "bot": "gamma"});

    let done = story.as_bot("bot:gamma").await;
    done.journal("swept the flue").await;
    done.wrap("the flue is swept").await;
    story
        .refused_at_the_door("start_here", by_name.clone())
        .await;

    let live = story.as_bot("bot:gamma").await;
    live.journal("oiled the hinge").await;
    let (report, _) = story.call("start_here", by_name).await;
    let body = report.json();
    assert_eq!(body["session"]["run"], live.run(), "{body}");
}

#[tokio::test]
async fn a_role_is_refused_while_its_lease_runs_and_taken_after_it_ran_out() {
    let minutes = |n: u64| Duration::from_secs(n * 60);
    let story = Story::begin_on_the_real_lease("bot:otto").await;
    let s = story.session().await;
    s.add("bot:gamma", "Gamma").await;
    let claim = || json!({"bot": "gamma", "brief": true, "claim": "carpool", "resume": "new"});
    let claimed = |answer: &Answer| -> Value { answer.json()["session"]["claim"].clone() };

    let (first, holder) = story
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "carpool"}),
        )
        .await;
    assert_eq!(claimed(&first)["status"], "taken", "{}", first.raw());
    let holder = holder.expect("the first boot hands back a run");

    let (early, _) = story.call("start_here", claim()).await;
    assert_eq!(claimed(&early)["status"], "refused", "{}", early.raw());
    assert_eq!(claimed(&early)["holder"], holder.run(), "{}", early.raw());

    // The same stores, read by a clock past the 45 minutes a lease lasts.
    let later = story
        .restarted_on_a_lease_of_a_clock_ahead_by(minutes(45), minutes(46))
        .await;
    let (late, taker) = later.call("start_here", claim()).await;
    assert_eq!(claimed(&late)["status"], "taken", "{}", late.raw());
    let taker = taker.expect("the late boot hands back a run");
    let role = taker
        .call("recall", json!({"subject": "role:carpool"}))
        .await;
    let role = role.json();
    assert_eq!(
        role["objects"][0]["fields"]["holder"],
        taker.run(),
        "{role}"
    );
}
