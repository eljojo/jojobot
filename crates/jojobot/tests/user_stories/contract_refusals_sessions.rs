//! **This file is a contract, not a story.** The refusals about a session and
//! about the door that starts one, each got by a call from outside. The shape of
//! a row is in `contract_refusal_table`. A `"sid": null` in a call sends no key,
//! where the harness would otherwise send the session's own.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, second};
use super::dsl::Story;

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
            // The beat comes first: on a run with no record, the refused call
            // starts one.
            vec![a_beat()],
            first("journal", json!({"entry": "  "})),
            Some(json!("")),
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
            Some(json!("")),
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
                vec![
                    first(
                        "add_entity",
                        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
                               "source": "user-named", "root": true}),
                    ),
                    first(
                        "capture",
                        json!({"subject": "topic:instance", "content": "who runs this",
                               "sets": {"operator": "person:milhouse"}}),
                    ),
                    second(
                        "start_here",
                        json!({"bot": "otto", "ask_for_code": true, "sid": null}),
                    ),
                ],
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

/// **`Closed` needs a run that went quiet**, which is a restart on a later day
/// and so no row of the table. The server runs on the lease an instance has.
#[tokio::test]
async fn a_key_of_a_run_that_went_quiet_is_closed() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    one.call("journal", json!({"entry": "the kiln is cold"}))
        .await;
    let later = story
        .restarted_on_the_real_lease_pretending_it_is("2099-01-01")
        .await;
    let probe = later.as_bot("bot:otto").await;
    let before = later.log_events().await;
    let answer = probe
        .refusal_body(
            "journal",
            json!({"entry": "the kiln is hot", "sid": one.sid()}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "Closed", "{answer}");
    assert_eq!(answer["fix_by"], "change", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(before, later.log_events().await, "{answer}");
}
