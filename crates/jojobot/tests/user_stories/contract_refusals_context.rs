//! **This file is a contract, not a story.** The refusals that the serving
//! layer makes by its own name, each got by a call from outside. The shape of a
//! row is in `contract_refusal_table`.
//!
//! These names are in `CONTEXT_REFUSAL_CODES` (`jojobot-mcp/src/answer.rs`) and
//! no code raises them, so no caller can get them: `BlockedResult`,
//! `DeclinedOrLifted`, `MailboxBlockedBody`, `MailboxDeclinedArms`,
//! `MailboxMalformed`, `MailboxNotYourMessage`, `MailboxQuarantined`,
//! `MailboxQuarantinedOnPurpose`, `MemoryDeclinedArms`, `MemoryRefusal`,
//! `SessionRefusal` and `TooBigToRead`. The list in `answer.rs` is the one
//! place that holds each name, apart from the unit tests of the builder.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, marge};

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

fn add(kind: &str, slug: &str, name: &str) -> Call {
    first(
        "add_entity",
        json!({"kind": kind, "handle": slug, "name": name,
               "source": "user-named", "root": true}),
    )
}

fn post(to: &str) -> Call {
    first(
        "post_message",
        json!({"to": to, "body": "the kiln is cold"}),
    )
}

fn context_rows() -> Vec<Row> {
    vec![
        Row {
            fix_by: "",
            ..row("ProtocolError", vec![], first("zeta", json!({})), None)
        },
        row(
            "AskedByName",
            vec![],
            first("recall", json!({"view": "board"})),
            Some(json!("view:board")),
        ),
        row(
            "Declared",
            vec![],
            first("recall", json!({"answers_type": "zeta"})),
            Some(json!("")),
        ),
        Row {
            candidates: &["thing:gamma"],
            ..row(
                "HandleTaken",
                vec![add("thing", "gamma", "Gamma")],
                add("thing", "gamma", "Gamma"),
                Some(json!("thing:gamma")),
            )
        },
        Row {
            candidates: &["thing:gamma"],
            ..row(
                "NearName",
                vec![add("thing", "gamma", "Gamma")],
                add("thing", "theta", "Gamma"),
                Some(json!("thing:theta")),
            )
        },
        row(
            "NotYours",
            vec![add("bot", "theta", "Theta"), post("theta")],
            marge("read_message", json!({"message_id": "$id"})),
            Some(json!("$id")),
        ),
        row(
            "NoBoxFor",
            vec![],
            first("read_mailbox", json!({"sid": null})),
            Some(json!("")),
        ),
        row(
            "OperatorsBox",
            vec![add("person", "milhouse", "Milhouse")],
            post("person:milhouse"),
            Some(json!("person:milhouse")),
        ),
        // The record refuses a bot as the operator, so the fold of the
        // operator into a bot is what puts one there.
        row(
            "RefusesANonPersonOperator",
            vec![
                add("bot", "theta", "Theta"),
                add("person", "milhouse", "Milhouse"),
                first(
                    "capture",
                    json!({"subject": "topic:instance", "content": "who runs this",
                           "sets": {"operator": "person:milhouse"}}),
                ),
                first(
                    "merge_entities",
                    json!({"duplicate": "person:milhouse", "survivor": "bot:theta"}),
                ),
            ],
            post("bot:theta"),
            Some(json!("bot:theta")),
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_the_serving_layer_answers_from_outside() {
    check(context_rows()).await;
}
