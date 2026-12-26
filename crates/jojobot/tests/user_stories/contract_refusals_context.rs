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
        row("ProtocolError", vec![], first("zeta", json!({})), None),
        row(
            "AskedByName",
            vec![],
            first("recall", json!({"view": "board"})),
            None,
        ),
        row(
            "Declared",
            vec![],
            first("recall", json!({"answers_type": "zeta"})),
            None,
        ),
        row(
            "HandleTaken",
            vec![add("thing", "gamma", "Gamma")],
            add("thing", "gamma", "Gamma"),
            None,
        ),
        row(
            "NearName",
            vec![add("thing", "gamma", "Gamma")],
            add("thing", "theta", "Gamma"),
            None,
        ),
        row(
            "NotYours",
            vec![add("bot", "theta", "Theta"), post("theta")],
            marge("read_message", json!({"message_id": "$id"})),
            None,
        ),
        row(
            "NoBoxFor",
            vec![],
            first("read_mailbox", json!({"sid": null})),
            None,
        ),
        row(
            "OperatorsBox",
            vec![add("person", "milhouse", "Milhouse")],
            post("person:milhouse"),
            None,
        ),
        row(
            "RefusesANonPersonOperator",
            vec![
                add("bot", "theta", "Theta"),
                first(
                    "capture",
                    json!({"subject": "topic:instance", "content": "who runs this",
                           "sets": {"operator": "bot:theta"}}),
                ),
            ],
            post("bot:theta"),
            None,
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_the_serving_layer_answers_from_outside() {
    check(context_rows()).await;
}
