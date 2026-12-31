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

/// Arguments that a verb takes, so that what it refuses is the key. `letter` is the id of the
/// operator's message. A verb that needs some and is not named here is refused for that instead.
fn enough_for(verb: &str, letter: &str) -> Value {
    let otto = "bot:otto";
    match verb {
        "add_entity" => {
            json!({"kind": "thing", "handle": "zeta", "name": "Zeta", "source": "user-named"})
        }
        "archive_entity" => json!({"handle": otto, "reason": "gone"}),
        "capture" => json!({"subject": otto, "content": "sits in"}),
        "declare_type" => json!({"name": "kiln", "fields": []}),
        "journal" | "amend_journal" => json!({"entry": "from the old key"}),
        "merge_entities" => json!({"duplicate": "thing:zeta", "survivor": "thing:gamma"}),
        "post_message" => json!({"to": otto, "body": "from the old key"}),
        "put_document" | "read_document" => json!({"document": "document:zeta"}),
        "read_message" | "mark_processed" => json!({"message_id": letter}),
        "rename_entity" => json!({"handle": "thing:zeta", "to": "thing:gamma"}),
        "retract" => json!({"address": "bot:otto#f1"}),
        "set_charter" => json!({"bot": "otto", "prose": "from the old key"}),
        "update_entity" => json!({"handle": otto, "name": "Otto"}),
        "update_fact" => json!({"address": "bot:otto#f1", "content": "sits in"}),
        "wrap_session" => json!({"story": "from the old key"}),
        _ => json!({}),
    }
}

/// The key of a run whose bot is no bot now, as an older build could leave it, opens nothing. It
/// is tried on **every verb that the server lists with a `sid`**, so a verb that is new is tried
/// too. The bot became a thing, and the thing was merged into the operator, who has new mail.
#[tokio::test]
async fn a_key_whose_bot_is_no_bot_now_is_refused_by_every_verb() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:kappa", "Kappa").await;
    s.add("person:marge", "Marge").await;
    the_operator_is(&s, "person:marge").await;
    let letter = s.post("person:marge", "the figure", FIGURE).await;
    s.fact("person:marge", "keeps a semaphore").await;
    let kappa = story.as_bot("bot:kappa").await;
    kappa.journal("tends the kiln").await;
    story
        .rename_past_the_guard("bot:kappa", "thing:lambda")
        .await;

    let head = story.as_bot("bot:assistant").await;
    let verbs = kappa.verbs_publishing("sid").await;
    assert!(verbs.len() > 20, "{verbs:?}");
    for became in ["thing:lambda", "person:marge"] {
        if became == "person:marge" {
            head.merge_entities("thing:lambda", became, "one, twice", None)
                .await;
        }
        let calls = verbs
            .iter()
            .map(|verb| (verb.as_str(), enough_for(verb, &letter)));
        for (verb, args) in calls.chain([("start_here", json!({"compacted": true}))]) {
            let before = story.log_events().await;
            let answer = told(&kappa, verb, args.clone()).await;
            assert_eq!(story.log_events().await, before, "{verb} wrote");
            assert!(
                !answer.to_string().contains("semaphore"),
                "{verb}: {answer}"
            );
            // These two are the way back to a key, so they answer whoever asks, as nobody.
            if ["ping", "start_here"].contains(&verb) && args == json!({}) {
                assert_eq!(answer["carried_session"], "gone", "{verb}: {answer}");
                assert!(answer.get("status_bar").is_none(), "{verb}: {answer}");
                assert!(answer.get("identity").is_none(), "{verb}: {answer}");
            } else {
                let said = format!("its bot is now '{became}'");
                assert_eq!(answer["status"], "blocked", "{verb}: {answer}");
                // The id of a person's message is refused before the key is asked about.
                let private = verb == "read_message" && answer["refusal_code"] == "PrivateBox";
                let of_the_key = answer.to_string().contains(&said);
                assert!(of_the_key || private, "{verb}: {answer}");
            }
            let held = story.mail_held_by("person:marge").await;
            assert_eq!(held, (1, 0, 0), "after {verb}");
        }
    }
}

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

/// A row that cannot be read is mail too. Who it is for goes by the kind of its owner.
#[tokio::test]
async fn a_person_with_only_an_unreadable_row_is_not_renamed_into_a_bot() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lenny", "Lenny").await;
    story.mail_is_unreadable_in("person:lenny", "4212").await;
    let head = story.as_bot("bot:assistant").await;

    let rename = json!({"handle": "person:lenny", "to": "bot:lambda"});
    let refused = head.refused("rename_entity", rename).await;

    let said = refused.json();
    assert_eq!(
        said["refusal_code"], "MailboxRenameWouldChangeWhoMayRead",
        "{said}"
    );
}

#[tokio::test]
async fn a_person_with_only_an_unreadable_row_is_not_merged_into_a_bot() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:lenny", "Lenny").await;
    s.add("bot:kappa", "Kappa").await;
    story.mail_is_unreadable_in("person:lenny", "4212").await;
    let head = story.as_bot("bot:assistant").await;

    let merge = json!({"duplicate": "person:lenny", "survivor": "bot:kappa",
                       "reason": "entered twice"});
    let refused = head.refused("merge_entities", merge).await;

    let said = refused.json();
    assert_eq!(
        said["refusal_code"], "MergeWouldChangeWhoMayReadMail",
        "{said}"
    );
}

/// An older build let a bot with mail become a thing. Who wrote a letter still reads it, and no
/// other bot does.
#[tokio::test]
async fn the_mail_of_a_bot_that_became_a_thing_is_told_to_its_sender_alone() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:kappa", "Kappa").await;
    let letter = s.post("bot:kappa", "the figure", FIGURE).await;
    story
        .rename_past_the_guard("bot:kappa", "thing:lambda")
        .await;

    let read = json!({"message_id": letter});
    s.call("read_message", read.clone()).await.says(FIGURE);
    let marge = story.as_bot("bot:marge").await;
    let said = marge.refused("read_message", read).await.json();
    assert_eq!(said["refusal_code"], "NotYours", "{said}");
    assert!(!said.to_string().contains(FIGURE), "{said}");
}

/// An older build let a bot with mail become a thing, and the thing keeps that mail.
#[tokio::test]
async fn a_thing_that_keeps_the_mail_of_a_bot_is_not_renamed_into_a_person() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:kappa", "Kappa").await;
    s.post("bot:kappa", "the figure", FIGURE).await;
    story
        .rename_past_the_guard("bot:kappa", "thing:lambda")
        .await;
    let head = story.as_bot("bot:assistant").await;

    let rename = json!({"handle": "thing:lambda", "to": "person:kappa"});
    let refused = head.refused("rename_entity", rename).await;

    let said = refused.json();
    assert_eq!(
        said["refusal_code"], "MailboxRenameWouldChangeWhoMayRead",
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
