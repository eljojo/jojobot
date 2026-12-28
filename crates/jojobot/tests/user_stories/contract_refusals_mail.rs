//! **This file is a contract, not a story.** The refusals about mail, each got by
//! a call from outside. The shape of a row is in `contract_refusal_table`, and
//! `$id` there is the id of the newest message the row posted.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, carries, check, first, marge, refuses};
use super::dsl::{Session, Story};

/// `bot:marge` exists, and so has a box.
fn a_colleague() -> Call {
    first(
        "add_entity",
        json!({"kind": "bot", "handle": "marge", "name": "Marge", "source": "user-named"}),
    )
}

/// `bot:marge` reports to `bot:otto`, which makes `bot:otto` head the chart.
fn a_report() -> Call {
    first(
        "add_entity",
        json!({"kind": "bot", "handle": "marge", "name": "Marge", "source": "user-named",
               "sets": {"reports_to": "bot:otto"}}),
    )
}

fn a_person() -> Call {
    first(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "source": "user-named", "root": true}),
    )
}

fn names_the_operator() -> Call {
    first(
        "capture",
        json!({"subject": "topic:instance", "content": "who the operator is",
               "sets": {"operator": "person:milhouse"}}),
    )
}

fn post(to: &str) -> Call {
    first(
        "post_message",
        json!({"to": to, "body": "the kiln is cold"}),
    )
}

fn marge_processes() -> Call {
    marge("mark_processed", json!({"message_id": "$id"}))
}

fn marge_quarantines() -> Call {
    marge(
        "mark_processed",
        json!({"message_id": "$id", "quarantine": "not meant for this box"}),
    )
}

fn row(code: &'static str, needs: Vec<Call>, call: Call, attempted: Option<Value>) -> Row {
    Row {
        code,
        needs,
        call,
        fix_by: "change",
        attempted,
        candidates: &[],
    }
}

fn message_rows() -> Vec<Row> {
    vec![
        row(
            "SubjectDeclined",
            vec![a_colleague()],
            first(
                "post_message",
                json!({"to": "marge", "subject": "the `kiln`", "body": "it is cold"}),
            ),
            Some(json!("the `kiln`")),
        ),
        row(
            "InvalidMessageId",
            vec![],
            first("read_message", json!({"message_id": "no such id"})),
            Some(json!("no such id")),
        ),
        row(
            "UnknownMessage",
            vec![],
            first("read_message", json!({"message_id": "abcdefgh23456789"})),
            Some(json!("abcdefgh23456789")),
        ),
        row(
            "NotYourMessage",
            vec![a_colleague(), post("marge")],
            first("mark_processed", json!({"message_id": "$id"})),
            Some(json!("$id")),
        ),
        row(
            "AlreadyProcessed",
            vec![a_colleague(), post("marge"), marge_processes()],
            marge_quarantines(),
            Some(json!("$id")),
        ),
        Row {
            fix_by: "person",
            ..row(
                "QuarantinedOnPurpose",
                vec![a_colleague(), post("marge"), marge_quarantines()],
                marge("read_message", json!({"message_id": "$id"})),
                Some(json!("$id")),
            )
        },
        row(
            "RefusesAMessageId",
            vec![a_colleague(), post("marge")],
            first("retract", json!({"address": "$id"})),
            Some(json!("$id")),
        ),
    ]
}

fn posting_rows() -> Vec<Row> {
    vec![
        row(
            "InvalidMessage",
            vec![a_colleague()],
            first("post_message", json!({"to": "marge", "body": "  "})),
            Some(json!("")),
        ),
        row(
            "NoSuchAddressee",
            vec![],
            post("zeta"),
            Some(json!("bot:zeta")),
        ),
        row(
            "CannotSupersede",
            vec![a_colleague(), post("marge")],
            first(
                "post_message",
                json!({"to": "otto", "body": "the kiln is hot", "supersedes": "$id"}),
            ),
            Some(json!("$id")),
        ),
        row(
            "ListSent",
            vec![],
            first("list_sent", json!({"limit": 0})),
            Some(json!("list_sent")),
        ),
    ]
}

fn operator_rows() -> Vec<Row> {
    vec![
        row(
            "OperatorPostNotAllowed",
            vec![a_colleague(), a_person(), names_the_operator()],
            post("person:milhouse"),
            Some(json!("bot:otto")),
        ),
        row(
            "PrivateBox",
            vec![
                a_report(),
                a_person(),
                names_the_operator(),
                post("person:milhouse"),
            ],
            marge("read_message", json!({"message_id": "$id"})),
            Some(json!("$id")),
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_message_answers_from_outside() {
    check(message_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_a_post_answers_from_outside() {
    check(posting_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_the_operators_mail_answers_from_outside() {
    check(operator_rows()).await;
}

/// A bot whose box wears the name a box of `person:milhouse` takes.
const AS_A_PERSONS_BOX: &str = "person-milhouse";

/// `person:milhouse` is the operator, and `bot:otto` may post to them.
async fn an_operator(story: &Story, one: &Session) {
    one.call(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "source": "user-named", "root": true}),
    )
    .await;
    one.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who the operator is",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    story.permit_operator_posts("bot:otto").await;
}

fn to_the_operator() -> Value {
    json!({"to": "person:milhouse", "body": "the kiln is cold"})
}

#[tokio::test]
async fn a_post_that_would_open_a_taken_box_name_is_blocked() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    an_operator(&story, &one).await;
    one.call(
        "add_entity",
        json!({"kind": "bot", "handle": AS_A_PERSONS_BOX, "name": "Kiln",
               "source": "user-named"}),
    )
    .await;
    let answer = refuses(
        &story,
        &one,
        ("post_message", to_the_operator()),
        "MailboxBlocked",
        "change",
    )
    .await;
    carries(&answer, Some(json!(AS_A_PERSONS_BOX)), &[]);
}

/// **A rename that moved the thing and not its box leaves the box to the next
/// boot**, and that boot meets the name taken. The boot is answered: the refusal
/// code is in the block of the box.
#[tokio::test]
async fn a_boot_that_cannot_finish_a_box_rename_says_the_name_is_taken() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    an_operator(&story, &one).await;
    one.add("bot:marge", "Marge").await;
    // A former build moved the thing in one save and its box in another. The
    // writer's rename moves the thing alone, which is that half-done state.
    story
        .writes()
        .rename_entity(
            &jojobot_domain::memory::EntityId("bot:marge".into()),
            &jojobot_domain::memory::EntityId(format!("bot:{AS_A_PERSONS_BOX}")),
            None,
            jiff::civil::date(2026, 6, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is admitted")
        .written()
        .expect("the rename lands");
    one.call("post_message", to_the_operator()).await;
    let before = story.log_events().await;
    let booted = one
        .attempt(
            "start_here",
            json!({"bot": AS_A_PERSONS_BOX, "brief": true, "sid": null}),
        )
        .await;
    let held = &booted["identity"]["owned_mailbox"];
    assert_eq!(held["refusal_code"], "NameTaken", "{booted}");
    assert_eq!(held["healed"], false, "{booted}");
    assert_eq!(held["fix_by"], "change", "{booted}");
    carries(held, None, &[]);
    // The boot issues its key and writes nothing of the box.
    assert_eq!(
        story.log_events().await[before.len()..],
        ["SessionsSessionKeyIssued"]
    );
}

/// **No bot reads the operator's box, whatever its handle spells.** An old
/// rename moved the thing and not its box, so this bot's handle gives the name of
/// the operator's box. The bot reaches its own mail and none of the operator's.
#[tokio::test]
async fn a_bot_whose_handle_spells_the_operators_box_name_reads_none_of_it() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    an_operator(&story, &one).await;
    one.add("bot:marge", "Marge").await;
    let own = one
        .attempt(
            "post_message",
            json!({"to": "marge", "body": "the teapot is full"}),
        )
        .await;
    story
        .writes()
        .rename_entity(
            &jojobot_domain::memory::EntityId("bot:marge".into()),
            &jojobot_domain::memory::EntityId(format!("bot:{AS_A_PERSONS_BOX}")),
            None,
            jiff::civil::date(2026, 6, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename is admitted")
        .written()
        .expect("the rename lands");
    let operators = one.attempt("post_message", to_the_operator()).await;
    let own = own["id"].as_str().expect("an id").to_string();
    let operators = operators["id"].as_str().expect("an id").to_string();

    let bot = story.as_bot(&format!("bot:{AS_A_PERSONS_BOX}")).await;
    let read = bot.attempt("read_mailbox", json!({})).await.to_string();
    assert!(read.contains(&own), "its own mail: {read}");
    assert!(!read.contains(&operators), "{read}");
    for (tool, args) in [
        ("read_mailbox", json!({"new_only": false})),
        ("search", json!({"query": "kiln", "include_mail": true})),
        ("list_sent", json!({})),
        ("read_message", json!({"message_id": operators})),
        ("mark_processed", json!({"message_id": operators})),
    ] {
        let answer = bot.attempt(tool, args).await.to_string();
        assert!(!answer.contains("cold"), "{tool}: {answer}");
        if tool == "search" {
            assert!(!answer.contains(&operators), "{tool}: {answer}");
        }
        if matches!(tool, "read_message" | "mark_processed") {
            assert!(answer.contains("blocked"), "{tool}: {answer}");
        }
    }
}
