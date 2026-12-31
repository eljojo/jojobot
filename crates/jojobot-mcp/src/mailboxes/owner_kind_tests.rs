//! **A bot's run takes and closes mail of a bot's box only, as the box is when the write reads
//! it.** Each case changes who the box belongs to after the verb's first check, and before the
//! write reads the State.

use crate::harness::*;
use crate::mailboxes::testing::*;
use jojobot_domain::mailbox::MessageId;
use serde_json::json;

const NEEDLE: &str = "quarterdeck";

/// What a verb answered, in words, whether it answered or refused.
async fn said(jojobot: &crate::Jojobot, tool: &'static str, args: serde_json::Value) -> String {
    match jojobot.call(tool, args).await {
        Ok(result) => json_of(&result).to_string(),
        Err(refused) => refused.to_string(),
    }
}

/// The id of the one message left for `owner`.
fn left_for(jojobot: &crate::Jojobot, owner: &str) -> MessageId {
    let held = mail_of(jojobot).of(owner);
    assert_eq!(held.len(), 1, "one message is left for {owner}");
    held[0].id.clone()
}

/// Theta, a bot, and the operator Lenny with one message that theta posted to them.
async fn theta_and_the_operator() -> (crate::Jojobot, Served, String, MessageId) {
    let (jojobot, world) = mailbox_world();
    let theta = owning(&jojobot, "theta").await;
    make_bot(&jojobot, "epsilon").await;
    let lenny = a_persons_box(&jojobot, "lenny").await;
    send(&jojobot, &lenny, "theta", NEEDLE).await;
    let id = left_for(&jojobot, &lenny);
    (jojobot, world, theta, id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_take_by_a_bot_merged_into_a_person_takes_none_of_their_mail() {
    let (jojobot, world, theta, _) = theta_and_the_operator().await;
    let racing = handler_on(&world.racing_ahead_of_the_next_read(|world| {
        world.merge_past_the_guard("bot:theta", "person:lenny");
    }));

    let answer = said(&racing, "read_mailbox", json!({"sid": theta})).await;

    assert!(!answer.contains(NEEDLE), "{answer}");
    assert_eq!(mail_of(&jojobot).counts("person:lenny").new, 1, "{answer}");
    assert!(!answer.contains("nobody"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_merged_into_a_person_finishes_none_of_their_mail() {
    let (jojobot, world, theta, id) = theta_and_the_operator().await;
    let racing = handler_on(&world.racing_ahead_of_the_next_read(|world| {
        world.merge_past_the_guard("bot:theta", "person:lenny");
    }));

    let args = json!({"sid": theta, "message_id": id.0});
    let answer = said(&racing, "mark_processed", args).await;

    assert_eq!(mail_of(&jojobot).counts("person:lenny").new, 1, "{answer}");
    assert!(!answer.contains("nobody"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_merged_into_a_person_quarantines_none_of_their_mail() {
    let (jojobot, world, theta, id) = theta_and_the_operator().await;
    let racing = handler_on(&world.racing_ahead_of_the_next_read(|world| {
        world.merge_past_the_guard("bot:theta", "person:lenny");
    }));

    let args = json!({"sid": theta, "message_id": id.0, "quarantine": "not for me"});
    let answer = said(&racing, "mark_processed", args).await;

    assert_eq!(mail_of(&jojobot).counts("person:lenny").new, 1, "{answer}");
    assert!(!answer.contains("nobody"), "{answer}");
}

/// The box of the caller is a person's by the time its own message is taken.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_of_its_own_message_takes_none_from_a_box_that_became_a_persons() {
    let (jojobot, world) = mailbox_world();
    let theta = owning(&jojobot, "theta").await;
    send(&jojobot, "theta", "epsilon", NEEDLE).await;
    let id = left_for(&jojobot, "bot:theta");
    let racing = handler_on(&world.racing_ahead_of_the_next_read(|world| {
        world.rename_past_the_guard("bot:theta", "person:theta");
    }));

    let args = json!({"sid": theta, "message_id": id.0});
    let answer = said(&racing, "read_message", args).await;

    assert!(!answer.contains(NEEDLE), "{answer}");
    assert_eq!(mail_of(&jojobot).counts("person:theta").new, 1, "{answer}");
}

/// A poll counts a bot's mail only, at whatever look of its verb the bot is merged.
#[tokio::test(flavor = "multi_thread")]
async fn a_poll_tells_a_bot_merged_into_a_person_no_count_of_their_mail() {
    let mut landed_late = false;
    for nth in 0..12 {
        let (jojobot, world, theta, _) = theta_and_the_operator().await;
        let racing = handler_on(&world.racing_ahead_of_look(nth, |world| {
            world.merge_past_the_guard("bot:theta", "person:lenny");
        }));

        let args = json!({"sid": theta, "counts_only": true});
        let answer = said(&racing, "read_mailbox", args).await;

        let told: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
        assert_ne!(told["counts"]["new"], 1, "look {nth}: {answer}");
        assert!(!answer.contains("not held"), "look {nth}: {answer}");
        landed_late |= told["counts"]["new"] == 0;
        assert_eq!(mail_of(&jojobot).counts("person:lenny").new, 1, "{answer}");
    }
    assert!(landed_late, "no merge came after the count");
}

/// The status bar asks for the mail of the bot it knew when the call began.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_bar_counts_no_mail_of_a_person_the_bot_was_merged_into() {
    let (jojobot, world, ..) = theta_and_the_operator().await;
    world.merge_past_the_guard("bot:theta", "person:lenny");

    let counted = jojobot.own_mail_counts(&jojobot_domain::memory::EntityId("bot:theta".into()));

    assert_eq!(counted, None);
    assert_eq!(mail_of(&jojobot).counts("person:lenny").new, 1);
}
