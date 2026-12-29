//! **What a write names on its receipt, and what it leaves on the thing**: the default it applied,
//! the keys an edit did not clear, and the seats a bot's own count gives.

use super::testing::*;
use crate::harness::with_args;
use crate::harness::*;
use serde_json::json;

/// A rule starred on a bot, as the bot's own claim.
fn a_starred_rule(content: &str) -> serde_json::Value {
    with_args(
        capture_args("bot:gamma", content),
        json!({"fields": {"starred": "true"}}),
    )
}

/// A bot whose own `rule_seats` hold more than the default carries `seats` on a
/// write only when its rules pass THAT number.
async fn gamma_with_twenty_seats(healthy: &crate::Jojobot) {
    make_bot(healthy, "gamma").await;
    capture_ok(
        healthy,
        with_args(
            capture_args("bot:gamma", "twenty seats"),
            json!({"sets": {"rule_seats": "20"}}),
        ),
    )
    .await;
}

/// **A rule starred on a bot that holds twenty seats lands as the eighth.** The bot's
/// own `rule_seats` hold more than the default seven, so the eighth star is not refused as
/// if the bot held the default.
#[tokio::test]
async fn an_eighth_star_lands_on_a_bot_that_holds_twenty_seats() {
    let healthy = handler();
    gamma_with_twenty_seats(&healthy).await;
    for n in 0..7 {
        let landed = capture_ok(&healthy, a_starred_rule(&format!("rule number {n}"))).await;
        assert!(
            landed.get("address").is_some(),
            "twenty seats hold them: {landed}"
        );
    }
    let eighth = capture_ok(&healthy, a_starred_rule("rule number 8")).await;
    assert!(eighth.get("address").is_some(), "the star lands: {eighth}");
}

/// A rhythm write that omits a policy names the default it applied.
#[tokio::test]
async fn a_rhythm_write_names_the_default_policy_it_applied() {
    let healthy = handler();
    ensure(&healthy, "thing:kettle").await;
    healthy
        .call(
            "add_entity",
            with_args(
                add_args("rhythm", "descale", "descale"),
                json!({"parent": "thing:kettle"}),
            ),
        )
        .await
        .expect("the rhythm is added");
    let schedule = |content: &str| {
        with_args(
            capture_args("rhythm:descale", content),
            json!({"sets": {"cadence_days": "30", "counts_from": "2026-08-01"}}),
        )
    };

    let told = capture_ok(&healthy, schedule("every thirty days")).await;
    assert!(
        told.to_string().contains("check_in_date"),
        "the receipt names the policy it applied: {told}"
    );
}

/// **An edit that clears two keys of a schedule leaves the third on the thing.**
#[tokio::test]
async fn a_half_cleared_schedule_keeps_the_remaining_fields() {
    let healthy = handler();
    ensure(&healthy, "thing:kettle").await;
    healthy
        .call(
            "add_entity",
            with_args(
                add_args("rhythm", "descale", "descale"),
                json!({"parent": "thing:kettle"}),
            ),
        )
        .await
        .expect("the rhythm is created");
    let written = capture_held(
        &healthy,
        with_args(
            capture_args("rhythm:descale", "the weekly schedule"),
            json!({"sets": {"cadence_days": "7", "advances_from": "check_in_date", "counts_from": "2026-08-01"}}),
        ),
    )
    .await;
    let address = address_of(&written);
    let receipt = with_stored_claim(
        &healthy,
        json_of(
            &healthy
                .call(
                    "update_fact",
                    with_args(
                        update_args(&address),
                        json!({"clear_fields": ["cadence_days", "advances_from"]}),
                    ),
                )
                .await
                .unwrap(),
        ),
    );
    assert_eq!(receipt["address"], address, "{receipt}");
    assert_eq!(receipt["subject"], "rhythm:descale", "{receipt}");
    let fields = healthy
        .reads
        .fields(&jojobot_domain::memory::EntityId("rhythm:descale".into()))
        .unwrap();
    assert_eq!(
        fields.get("counts_from").map(String::as_str),
        Some("2026-08-01")
    );
    assert!(!fields.contains_key("cadence_days") && !fields.contains_key("advances_from"));
}

/// **A seat count that is no number is refused by the count, on a capture and on an edit.**
#[tokio::test]
async fn a_seat_count_that_is_no_number_is_refused_on_a_capture_and_on_an_edit() {
    let healthy = handler();
    make_bot(&healthy, "gamma").await;
    let sid = writing_as(&healthy);
    let ask = async |verb: &str, args: serde_json::Value| {
        let asked = healthy.call(verb, with_args(args, json!({"sid": sid})));
        json_of(&asked.await.expect("the verb answers"))
    };
    let claim = capture_args("bot:gamma", "keeps a short list");
    let held = ask("capture", claim.clone()).await;
    let count = json!({"sets": {"rule_seats": "abc"}});
    let told = [
        ask("capture", with_args(claim, count.clone())).await,
        ask(
            "update_fact",
            with_args(update_args(&address_of(&held)), count),
        )
        .await,
    ];
    for refused in told {
        assert_eq!(refused["refusal_code"], "InvalidFact", "{refused}");
        let words = refused["how_to_proceed"].as_str().unwrap_or_default();
        assert!(
            words.contains("rule_seats") && words.contains("'abc'"),
            "{refused}"
        );
    }
}

/// What an answer serves of some layers when it has no room for any that may be left out.
fn with_no_room_for(layers: Vec<crate::answer::compose::Layer>) -> serde_json::Value {
    use crate::answer::compose::{Answer, Budget, compose};
    let none = Budget {
        layers: 1,
        ceiling: 1,
    };
    compose(
        &Answer::new(json!({}), layers),
        none,
        &Default::default(),
        None,
    )
    .served
}

/// **What waits for a review is counted in the block the boot puts under the identity of the bot
/// that reviews**, which no budget cuts.
#[tokio::test]
async fn what_waits_for_a_review_is_counted_in_its_block() {
    let jojobot = handler();
    ensure(&jojobot, "thread:alpha").await;
    let now = jojobot.reads.moment(jojobot.clock().now(), None);
    let thread = now.thing(&jojobot_domain::memory::EntityId("thread:alpha".into()));
    let waiting = (thread.expect("it is there").row, Default::default());
    let block = crate::Jojobot::review_queue_from(vec![waiting]);
    assert_eq!(block["count"], 1, "{block}");
}

/// **How much delivered mail is still owed rides every boot**, whatever the budget, and an empty
/// pile says nothing.
#[test]
fn what_is_still_owed_of_the_mail_rides_whatever_the_budget() {
    let body = with_no_room_for(crate::mailboxes::wire::owed_read_layers(3));
    let owed = body["owed"].as_str().expect("the count and retry guidance");
    assert!(owed.contains('3'), "{owed}");
    assert!(
        owed.contains("read_mailbox") && owed.contains("read_message"),
        "{owed}"
    );
    assert!(
        !owed.contains(['\n', '\r']) && !owed.contains("  "),
        "{owed}"
    );
    assert!(body.get("over_budget").is_some(), "{body}");
    assert!(crate::mailboxes::wire::owed_read_layers(0).is_empty());
}
