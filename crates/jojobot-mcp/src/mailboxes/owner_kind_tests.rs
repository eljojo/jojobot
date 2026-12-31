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

/// Whether the status bar of a caller tells of waiting mail.
fn tells_of_mail(jojobot: &crate::Jojobot, asking: &crate::caller::Caller) -> bool {
    let bar = jojobot.status_bar(asking);
    bar.iter()
        .any(|layer| layer.body.get("mail_waiting").is_some())
}

/// The caller of a call is read once. Its box is a person's by the time the answer is built.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_bar_counts_none_of_a_box_that_became_a_persons() {
    let (jojobot, world) = mailbox_world();
    let theta = owning(&jojobot, "theta").await;
    send(&jojobot, "theta", "epsilon", NEEDLE).await;
    let asking = jojobot.caller(Some(&theta)).unwrap().unwrap();
    assert!(tells_of_mail(&jojobot, &asking), "the bot is told of it");

    world.rename_past_the_guard("bot:theta", "person:theta");

    assert!(!tells_of_mail(&jojobot, &asking));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_count_of_a_box_that_became_a_persons_counts_none_of_their_mail() {
    let (jojobot, world) = mailbox_world();
    let theta = owning(&jojobot, "theta").await;
    send(&jojobot, "theta", "epsilon", NEEDLE).await;
    // The first read says who asks, and the second one counts.
    let racing = handler_on(&world.racing_ahead_of_a_state_read(2, |world| {
        world.rename_past_the_guard("bot:theta", "person:theta");
    }));

    let args = json!({"sid": theta, "counts_only": true});
    let answer = said(&racing, "read_mailbox", args).await;

    assert!(!answer.contains("\"new\":1"), "{answer}");
    assert!(!answer.contains("not held"), "{answer}");
}
