//! **This file is a contract, not a story.** The refusals about a session and
//! about the door that starts one, each got by a call from outside. The shape of
//! a row is in `contract_refusal_table`. A `"sid": null` in a call sends no key,
//! where the harness would otherwise send the session's own.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, second};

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

fn a_beat() -> Call {
    first("journal", json!({"entry": "the kiln is cold"}))
}

fn session_rows() -> Vec<Row> {
    vec![
        row(
            "InvalidEntry",
            vec![],
            first("journal", json!({"entry": "  "})),
            None,
        ),
        row(
            "SessionNothingToAmend",
            vec![],
            first("amend_journal", json!({"entry": "the kiln is hot"})),
            None,
        ),
        row(
            "SessionUnbound",
            vec![],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "it is cold", "sid": null}),
            ),
            None,
        ),
        row(
            "HandleDeclined",
            vec![],
            first(
                "journal",
                json!({"entry": "the kiln is cold", "sid": "sk-gamma"}),
            ),
            None,
        ),
        row(
            "Closed",
            vec![a_beat(), first("wrap_session", json!({"story": "done"}))],
            a_beat(),
            None,
        ),
        row(
            "BootingUnknown",
            vec![],
            second("start_here", json!({"bot": "zeta", "sid": null})),
            Some(json!("bot:zeta")),
        ),
        Row {
            fix_by: "retry",
            ..row(
                "AskForCode",
                vec![second(
                    "start_here",
                    json!({"bot": "otto", "ask_for_code": true, "sid": null}),
                )],
                second(
                    "start_here",
                    json!({"bot": "otto", "ask_for_code": true, "sid": null}),
                ),
                Some(json!("bot:otto")),
            )
        },
    ]
}

#[tokio::test]
async fn every_refusal_about_a_session_answers_from_outside() {
    check(session_rows()).await;
}
