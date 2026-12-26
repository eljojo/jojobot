//! **A call with two faults is refused for the same one first.** Each case sends
//! a tool both faults and reads which refusal answers, then sends the second
//! fault alone, so the second is shown to be a fault of its own.

use super::floor_merge_tests::a_bot_at_the_brink;
use crate::Jojobot;
use crate::harness::*;
use crate::mailboxes::testing::{a_persons_box, mailbox_handler, name_the_operator_as};
use crate::memory::testing::*;
use serde_json::{Value, json};

/// What one refused call said: its code and what was attempted.
async fn told(jojobot: &Jojobot, verb: &str, args: Value) -> (String, Value) {
    let answer = jojobot.call(verb, args).await.expect("a refusal answers");
    let body = blocked(&answer);
    let code = body["refusal_code"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal names its code: {body}"));
    (code.to_string(), body["attempted"].clone())
}

fn refusal(code: &str, attempted: &str) -> (String, Value) {
    (code.to_string(), json!(attempted))
}

fn rename(from: &str, to: &str, sid: &str) -> Value {
    json!({"handle": from, "to": to, "sid": sid})
}

/// A capture on `subject` by the bot of `sid`, with `more` over it.
fn capture(subject: &str, sid: &str, more: Value) -> Value {
    with_args(
        json!({"subject": subject, "content": "keeps the ledger", "sid": sid}),
        more,
    )
}

async fn add(jojobot: &Jojobot, kind: &str, slug: &str, name: &str) {
    let answer = jojobot
        .call(
            "add_entity",
            with_args(
                add_args(kind, slug, name),
                json!({"sid": writing_as(jojobot)}),
            ),
        )
        .await
        .expect("adds");
    assert_ne!(
        json_of(&answer)["status"],
        "blocked",
        "{}",
        text_of(&answer)
    );
}

/// Mail for `to`, so a change of who may read it is a fault.
async fn leave_mail(jojobot: &Jojobot, sid: &str, to: &str) {
    let post = json!({"to": to, "body": "keeps the ledger", "sid": sid});
    let answer = jojobot.call("post_message", post).await.expect("posts");
    let body = json_of(&answer);
    assert_ne!(body["status"], "blocked", "{body}");
}

async fn landed(jojobot: &Jojobot, args: Value) {
    let body = capture_ok(jojobot, args).await;
    assert_ne!(body["status"], "blocked", "{body}");
}

#[tokio::test]
async fn a_role_owner_is_judged_before_a_voucher_destination() {
    let jojobot = mailbox_handler();
    make_bot(&jojobot, "alpha").await;
    make_bot(&jojobot, "beta").await;
    let claimed = jojobot
        .call("start_here", json!({"bot": "alpha", "claim": "alpha"}))
        .await
        .expect("boots");
    assert_eq!(
        json_of(&claimed)["session"]["claim"]["status"],
        "taken",
        "{}",
        text_of(&claimed)
    );

    let other = as_bot(&jojobot, "beta");
    let both = rename("role:alpha", "voucher:beta", &other);
    assert_eq!(
        told(&jojobot, "rename_entity", both).await.0,
        "HandleDeclined"
    );
    let owner = as_bot(&jojobot, "alpha");
    let second = rename("role:alpha", "voucher:beta", &owner);
    assert_eq!(
        told(&jojobot, "rename_entity", second).await.0,
        "VoucherIssued"
    );
}

#[tokio::test]
async fn who_may_read_the_mail_is_judged_before_the_operator() {
    let jojobot = mailbox_handler();
    make_bot(&jojobot, "gamma").await;
    a_persons_box(&jojobot, "homer").await;
    let sid = as_bot(&jojobot, "gamma");
    let both = rename("person:homer", "bot:sigma", &sid);
    assert_eq!(
        told(&jojobot, "rename_entity", both.clone()).await.0,
        "RenameWouldUnseatTheOperator"
    );
    leave_mail(&jojobot, &sid, "person:homer").await;
    assert_eq!(
        told(&jojobot, "rename_entity", both.clone()).await.0,
        "MailboxRenameWouldChangeWhoMayRead"
    );
    // Another person is the operator now, so only the mail's privacy is at fault.
    // Changing the operator is for the bot that heads the chart.
    make_bot(&jojobot, "assistant").await;
    make_bot(&jojobot, "omega").await;
    make_bot(&jojobot, "epsilon").await;
    let assistant = as_bot(&jojobot, "assistant");
    landed(
        &jojobot,
        capture(
            "bot:omega",
            &assistant,
            json!({"sets": {"reports_to": "bot:epsilon"}}),
        ),
    )
    .await;
    let head = as_bot(&jojobot, "epsilon");
    name_the_operator_as(&jojobot, &head, "marge").await;
    assert_eq!(
        told(&jojobot, "rename_entity", both).await.0,
        "MailboxRenameWouldChangeWhoMayRead"
    );
}

#[tokio::test]
async fn who_may_read_the_mail_is_judged_before_a_handle_that_is_held() {
    let jojobot = mailbox_handler();
    make_bot(&jojobot, "alpha").await;
    make_bot(&jojobot, "beta").await;
    let sid = writing_as(&jojobot);
    leave_mail(&jojobot, &as_bot(&jojobot, "alpha"), "bot:beta").await;
    // `bot:alpha` holds the name, and a person's mail is read by other people
    // than a bot's.
    let both = rename("bot:beta", "person:alpha", &sid);
    assert_eq!(
        told(&jojobot, "rename_entity", both).await.0,
        "MailboxRenameWouldChangeWhoMayRead"
    );
    let second = rename("bot:beta", "bot:alpha", &sid);
    assert_eq!(told(&jojobot, "rename_entity", second).await.0, "NearName");
}

#[tokio::test]
async fn a_handle_that_is_held_is_judged_before_the_size_of_the_boot() {
    let jojobot = mailbox_handler();
    make_bot(&jojobot, "epsilon").await;
    a_bot_at_the_brink(&jojobot, "gamma").await;
    let sid = writing_as(&jojobot);
    let both = rename("bot:gamma", "bot:epsilon", &sid);
    assert_eq!(told(&jojobot, "rename_entity", both).await.0, "NearName");
    // The same growth with a free handle.
    let second = rename("bot:gamma", "bot:omicron", &sid);
    assert_eq!(
        told(&jojobot, "rename_entity", second).await.0,
        "BootTooHeavy"
    );
}

#[tokio::test]
async fn a_missing_subject_is_told_before_a_missing_edge_object() {
    let jojobot = mailbox_handler();
    add(&jojobot, "thing", "alpha", "Alpha").await;
    let sid = writing_as(&jojobot);
    let edge = json!({"shape": "about", "object": "thing:omega"});
    let both = capture("thing:zeta", &sid, edge.clone());
    assert_eq!(
        told(&jojobot, "capture", both).await,
        refusal("UnknownEntity", "thing:zeta")
    );
    let second = capture("thing:alpha", &sid, edge);
    assert_eq!(
        told(&jojobot, "capture", second).await,
        refusal("UnknownEntity", "thing:omega")
    );
}

#[tokio::test]
async fn a_missing_edge_object_is_told_before_a_missing_ref() {
    let jojobot = mailbox_handler();
    add(&jojobot, "thing", "alpha", "Alpha").await;
    let sid = writing_as(&jojobot);
    let refs = json!({"refs": ["thing:sigma"]});
    let both = capture(
        "thing:alpha",
        &sid,
        with_args(
            refs.clone(),
            json!({"shape": "about", "object": "thing:omega"}),
        ),
    );
    assert_eq!(
        told(&jojobot, "capture", both).await,
        refusal("UnknownEntity", "thing:omega")
    );
    let second = capture("thing:alpha", &sid, refs);
    assert_eq!(
        told(&jojobot, "capture", second).await,
        refusal("UnknownEntity", "thing:sigma")
    );
}

#[tokio::test]
async fn a_missing_ref_is_told_before_a_missing_field_link() {
    let jojobot = mailbox_handler();
    add(&jojobot, "thing", "alpha", "Alpha").await;
    let sid = writing_as(&jojobot);
    let fields = json!({"fields": {"keeper": "person:moe"}});
    let both = capture(
        "thing:alpha",
        &sid,
        with_args(fields.clone(), json!({"refs": ["thing:sigma"]})),
    );
    assert_eq!(
        told(&jojobot, "capture", both).await,
        refusal("UnknownEntity", "thing:sigma")
    );
    let second = capture("thing:alpha", &sid, fields);
    assert_eq!(
        told(&jojobot, "capture", second).await,
        refusal("UnknownEntity", "person:moe")
    );
}

#[tokio::test]
async fn a_missing_source_claim_is_told_before_a_missing_field_link() {
    let jojobot = mailbox_handler();
    add(&jojobot, "thing", "alpha", "Alpha").await;
    let sid = writing_as(&jojobot);
    let fields = json!({"fields": {"keeper": "person:moe"}});
    let both = capture(
        "thing:alpha",
        &sid,
        with_args(fields.clone(), json!({"derived_from": "thing:alpha#f9"})),
    );
    assert_eq!(
        told(&jojobot, "capture", both).await,
        refusal("UnknownFact", "thing:alpha#f9")
    );
    let second = capture("thing:alpha", &sid, fields);
    assert_eq!(
        told(&jojobot, "capture", second).await,
        refusal("UnknownEntity", "person:moe")
    );
}

#[tokio::test]
async fn a_role_lease_key_is_told_before_a_hand_written_due_day() {
    let jojobot = mailbox_handler();
    make_bot(&jojobot, "alpha").await;
    jojobot
        .call("start_here", json!({"bot": "alpha", "claim": "alpha"}))
        .await
        .expect("boots");
    let sid = as_bot(&jojobot, "alpha");
    let both = capture(
        "role:alpha",
        &sid,
        json!({"sets": {"holder": "x", "due_on": "2026-10-01"}}),
    );
    assert_eq!(told(&jojobot, "capture", both).await.0, "RoleFieldGuarded");
    let second = capture(
        "role:alpha",
        &sid,
        json!({"sets": {"due_on": "2026-10-01"}}),
    );
    assert_eq!(
        told(&jojobot, "capture", second).await.0,
        "RefusesAHandWrittenDueMoment"
    );
}

#[tokio::test]
async fn a_missing_source_system_is_told_before_a_held_number() {
    let jojobot = mailbox_handler();
    add(&jojobot, "topic", "kappa", "Kappa").await;
    let sid = writing_as(&jojobot);
    landed(
        &jojobot,
        capture(
            "topic:kappa",
            &sid,
            json!({"sets": {"numbers_by": "number"}}),
        ),
    )
    .await;
    for (slug, name) in [("alpha", "Alpha"), ("delta", "Delta")] {
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("thing", slug, name),
                    json!({"parent": "topic:kappa", "sid": sid}),
                ),
            )
            .await
            .expect("adds");
    }
    landed(
        &jojobot,
        capture("thing:alpha", &sid, json!({"sets": {"number": "1"}})),
    )
    .await;

    let number = json!({"sets": {"number": "1"}});
    let both = capture(
        "thing:delta",
        &sid,
        with_args(number.clone(), json!({"provenance": "observation"})),
    );
    assert_eq!(
        told(&jojobot, "capture", both).await.0,
        "UnsourcedObservation"
    );
    let second = capture("thing:delta", &sid, number);
    assert_eq!(told(&jojobot, "capture", second).await.0, "NumberTaken");
}

/// A bot with one thought, room for one, and a thought no longer than `cap`.
async fn a_full_room(jojobot: &Jojobot, cap: &str) -> String {
    make_bot(jojobot, "gamma").await;
    add(jojobot, "thing", "alpha", "Alpha").await;
    let manager = writing_as(jojobot);
    landed(
        jojobot,
        capture(
            "bot:gamma",
            &manager,
            json!({"sets": {"thought_capacity": "1", "thought_body_cap": cap}}),
        ),
    )
    .await;
    let sid = as_bot(jojobot, "gamma");
    landed(jojobot, thought(&sid, "a short one")).await;
    sid
}

fn thought(sid: &str, content: &str) -> Value {
    json!({"subject": "bot:gamma", "content": content, "shape": "connection",
           "object": "thing:alpha", "sid": sid})
}

#[tokio::test]
async fn a_thought_over_its_cap_is_told_before_a_full_room() {
    let jojobot = mailbox_handler();
    let sid = a_full_room(&jojobot, "20").await;
    let both = thought(&sid, "a thought that is much longer than twenty bytes");
    assert_eq!(told(&jojobot, "capture", both).await.0, "ThoughtTooLong");
    let second = thought(&sid, "another short");
    assert_eq!(told(&jojobot, "capture", second).await.0, "RoomFull");
}

#[tokio::test]
async fn a_full_room_is_told_before_a_full_record_ceiling() {
    let jojobot = mailbox_handler();
    let sid = a_full_room(&jojobot, "200").await;
    // A record ceiling is for a bot above this one or the assistant.
    make_bot(&jojobot, "assistant").await;
    let manager = as_bot(&jojobot, "assistant");
    landed(
        &jojobot,
        capture(
            "bot:gamma",
            &manager,
            json!({"sets": {"record_capacity": "1"}}),
        ),
    )
    .await;
    let both = thought(&sid, "another short");
    assert_eq!(told(&jojobot, "capture", both).await.0, "RoomFull");
    let second = capture("bot:gamma", &sid, json!({}));
    assert_eq!(told(&jojobot, "capture", second).await.0, "OverCapacity");
}
