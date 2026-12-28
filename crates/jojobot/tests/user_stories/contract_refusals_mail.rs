//! **This file is a contract, not a story.** The refusals about mail, each got by
//! a call from outside. The shape of a row is in `contract_refusal_table`, and
//! `$id` there is the id of the newest message the row posted.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, marge};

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
        // A replacement goes to the reader of the message it replaces: here the
        // first was a bot's and the second is the operator's…
        row(
            "CannotSupersede",
            vec![a_report(), a_person(), names_the_operator(), post("marge")],
            first(
                "post_message",
                json!({"to": "person:milhouse", "body": "the kiln is hot",
                       "supersedes": "$id"}),
            ),
            Some(json!("$id")),
        ),
        // …and here the first was the operator's and the second a bot's.
        row(
            "CannotSupersede",
            vec![
                a_report(),
                a_person(),
                names_the_operator(),
                post("person:milhouse"),
            ],
            first(
                "post_message",
                json!({"to": "marge", "body": "the kiln is hot", "supersedes": "$id"}),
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
        // A person with mail, no longer the operator, cannot become a bot that
        // would read it.
        row(
            "MailboxRenameWouldChangeWhoMayRead",
            vec![
                a_report(),
                a_person(),
                names_the_operator(),
                post("person:milhouse"),
                first(
                    "add_entity",
                    json!({"kind": "person", "handle": "lisa", "name": "Lisa",
                           "source": "user-named"}),
                ),
                first(
                    "capture",
                    json!({"subject": "topic:instance", "content": "who the operator is now",
                           "sets": {"operator": "person:lisa"}}),
                ),
            ],
            first(
                "rename_entity",
                json!({"handle": "person:milhouse", "to": "bot:milhouse"}),
            ),
            Some(json!("bot:milhouse")),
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
