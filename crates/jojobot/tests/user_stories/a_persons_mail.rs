//! "What the operator is told is for the operator. No bot gets to find out."
//!
//! A person's mail is read on that person's own page and nowhere else. These
//! stories walk each way a bot could learn something of it, beside the call
//! that does answer, so a refusal that fired on everything would not pass.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// The word every private body carries.
const NEEDLE: &str = "wiggum";

const FIGURE: &str = "the secret figure is wiggum";

/// `person` is the operator.
async fn the_operator_is(s: &Session, person: &str) {
    s.event_with(
        "topic:instance",
        "who the operator is",
        json!({"operator": person}),
        &[],
    )
    .await;
}

/// The answer to a call that is not expected to show anything of the mail.
async fn told(session: &Session, tool: &str, args: Value) -> Value {
    let answer = session.attempt(tool, args).await;
    assert!(!answer.to_string().contains(NEEDLE), "{tool}: {answer}");
    answer
}

/// A bot nobody ever wrote to that has become a person: the key its run holds
/// then names that person. The person's mail is still nobody's to read
/// through a key.
#[tokio::test]
async fn a_key_that_has_come_to_name_a_person_reads_nothing_of_their_mail() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:kappa", "Kappa").await;
    let kappa = story.as_bot("bot:kappa").await;
    let head = story.as_bot("bot:assistant").await;
    // A bot is not made a person in one step. It goes by a thing.
    for (from, to) in [
        ("bot:kappa", "thing:lambda"),
        ("thing:lambda", "person:kappa"),
    ] {
        head.call("rename_entity", json!({"handle": from, "to": to}))
            .await;
    }
    the_operator_is(&s, "person:kappa").await;
    let id = s.post("person:kappa", "the figure", FIGURE).await;
    assert_eq!(story.mail_held_by("person:kappa").await, (1, 0, 0));

    // ── the count in the status bar, on a call that is about something else ──
    let pinged = told(&kappa, "ping", json!({})).await;
    assert!(pinged["status_bar"]["mail_waiting"].is_null(), "{pinged}");

    // ── the poll, by count and by delivery ──────────────────────────────────
    for args in [json!({"counts_only": true}), json!({})] {
        let refused = told(&kappa, "read_mailbox", args).await;
        assert_eq!(refused["status"], "blocked", "{refused}");
    }
    for (tool, args) in [
        ("read_message", json!({"message_id": id})),
        ("mark_processed", json!({"message_id": id})),
    ] {
        let refused = told(&kappa, tool, args).await;
        assert_eq!(refused["status"], "blocked", "{tool}: {refused}");
    }
    told(
        &kappa,
        "search",
        json!({"query": "secret figure", "include_mail": true}),
    )
    .await;

    // ── a post hands the sender its waiting mail, and this sender has none to hand
    s.add("bot:sigma", "Sigma").await;
    let posted = told(
        &kappa,
        "post_message",
        json!({"to": "bot:sigma", "body": "from the old key"}),
    )
    .await;
    assert!(posted.get("your_mail").is_none(), "{posted}");
    assert!(posted["sender_mail_waiting_at_send"].is_null(), "{posted}");

    assert_eq!(story.mail_held_by("person:kappa").await, (1, 0, 0));
}

/// A bot is not made a person, with mail or without it.
#[tokio::test]
async fn a_bot_that_never_had_mail_is_not_renamed_into_a_person() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:kappa", "Kappa").await;
    let head = story.as_bot("bot:assistant").await;

    let rename = json!({"handle": "bot:kappa", "to": "person:kappa"});
    let refused = head.refused("rename_entity", rename).await;

    let said = refused.json();
    assert_eq!(
        said["refusal_code"], "MailboxRenameWouldChangeWhoMayRead",
        "{said}"
    );
}

#[tokio::test]
async fn a_bot_that_never_had_mail_is_not_merged_into_a_person() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:kappa", "Kappa").await;
    s.add("person:marge", "Marge").await;
    let head = story.as_bot("bot:assistant").await;

    let merge = json!({"duplicate": "bot:kappa", "survivor": "person:marge",
                       "reason": "entered twice"});
    let refused = head.refused("merge_entities", merge).await;

    let said = refused.json();
    assert_eq!(
        said["refusal_code"], "MergeWouldChangeWhoMayReadMail",
        "{said}"
    );
}

#[tokio::test]
async fn a_damaged_message_to_the_operator_tells_no_bot_anything() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:sigma", "Sigma").await;
    s.add("bot:marge", "Marge").await;
    s.names_lisa_the_operator().await;
    let sigma = story.as_bot("bot:sigma").await;
    let marge = story.as_bot("bot:marge").await;
    // A card neither box can read, planted in each.
    let (private, own) = ("4212".to_string(), "4213".to_string());
    story.mail_is_unreadable_in("person:lisa", &private).await;
    story.mail_is_unreadable_in("bot:sigma", &own).await;

    // ── reading it and retiring it say the box is private, and no more ──────
    for bot in [&sigma, &marge] {
        for tool in ["read_message", "mark_processed"] {
            let refused = told(bot, tool, json!({"message_id": private})).await;
            assert_eq!(refused["refusal_code"], "PrivateBox", "{tool}: {refused}");
            assert!(refused.get("reason").is_none(), "{tool}: {refused}");
        }
    }

    // ── the writer's outbox counts it and names neither it nor its box ──────
    let listed = told(&sigma, "list_sent", json!({"include_bodies": true})).await;
    assert_eq!(listed["unreadable_elsewhere"]["count"], 1, "{listed}");
    let report = listed["unreadable"].to_string();
    assert!(report.contains(&own), "its own damaged card: {listed}");
    assert!(!listed.to_string().contains(&private), "{listed}");
    let elsewhere = listed["unreadable_elsewhere"].to_string();
    assert!(!elsewhere.contains("lisa"), "{listed}");
}

#[tokio::test]
async fn the_status_bar_counts_no_bot_the_operators_waiting_mail() {
    let (story, sigma) = Story::begin_with_session("bot:sigma").await;
    sigma.add("bot:otto", "Otto").await;
    sigma.add("bot:marge", "Marge").await;
    sigma.names_lisa_the_operator().await;
    let otto = story.as_bot("bot:otto").await;
    let marge = story.as_bot("bot:marge").await;
    sigma.post("person:lisa", "the figure", FIGURE).await;

    for bot in [&otto, &sigma, &marge] {
        let pinged = told(bot, "ping", json!({})).await;
        assert!(pinged["status_bar"]["mail_waiting"].is_null(), "{pinged}");
    }
    // ── the positive: a bot's own waiting mail is counted ───────────────────
    sigma.post("bot:marge", "a note", "the flue is cold").await;
    let pinged = told(&marge, "ping", json!({})).await;
    assert_eq!(pinged["status_bar"]["mail_waiting"], 1, "{pinged}");
}

#[tokio::test]
async fn the_writers_own_receipt_names_the_message_and_says_it_is_private() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.names_lisa_the_operator().await;
    let id = s.post("person:lisa", "the figure", FIGURE).await;

    for args in [json!({}), json!({"include_bodies": true})] {
        let listed = told(&s, "list_sent", args).await;
        let receipt = listed["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|message| message["id"] == id.as_str())
            .unwrap_or_else(|| panic!("the writer does not see its message: {listed}"));
        assert_eq!(receipt["subject"], "the figure", "{receipt}");
        assert_eq!(receipt["private"], true, "{receipt}");
        assert!(receipt["sent_at"].is_string(), "{receipt}");
        for shown in receipt.as_object().expect("a receipt").keys() {
            assert!(
                ["id", "sent_at", "subject", "private", "how_to_read"].contains(&shown.as_str()),
                "the receipt shows {shown}: {receipt}"
            );
        }
    }
}

/// An older build could fold a person into a bot. The mail stays with the one
/// it was left for, so the bot that now answers for that name is handed none of
/// it.
#[tokio::test]
async fn a_bot_an_old_log_folded_a_person_into_is_handed_none_of_their_mail() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.add("bot:marge", "Marge").await;
    the_operator_is(&s, "person:milhouse").await;
    let private = s.post("person:milhouse", "the figure", FIGURE).await;
    s.post("bot:marge", "a note", "the flue is cold").await;
    // The operator changes, so the person left with the mail can be folded.
    s.add("person:lisa", "Lisa").await;
    let head = story.as_bot("bot:assistant").await;
    head.event_with(
        "topic:instance",
        "who the operator is now",
        json!({"operator": "person:lisa"}),
        &[],
    )
    .await;
    let story = story
        .folded_by_an_older_build("person:milhouse", "bot:marge")
        .await;

    let marge = story.as_bot("bot:marge").await;
    let pinged = told(&marge, "ping", json!({})).await;
    assert_eq!(pinged["status_bar"]["mail_waiting"], 1, "{pinged}");
    let counted = told(&marge, "read_mailbox", json!({"counts_only": true})).await;
    assert_eq!(counted["counts"]["new"], 1, "{counted}");
    let refused = told(&marge, "read_message", json!({"message_id": private})).await;
    assert_eq!(refused["refusal_code"], "PrivateBox", "{refused}");
    let delivered = told(&marge, "read_mailbox", json!({})).await;
    assert_eq!(
        delivered["count"], 1,
        "its own mail, and only that: {delivered}"
    );
}
