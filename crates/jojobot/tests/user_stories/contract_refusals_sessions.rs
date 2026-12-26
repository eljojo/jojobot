//! **This file is a contract, not a story.** The refusals about a session and
//! about the door that starts one, each got by a call from outside. The shape of
//! a row is in `contract_refusal_table`. A `"sid": null` in a call sends no key,
//! where the harness would otherwise send the session's own.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, carries, check, first, second};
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
    carries(&answer, Some(json!(one.run())), &[]);
    assert_eq!(answer["fix_by"], "change", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(before, later.log_events().await, "{answer}");
}

/// **Defect, pinned as it is today: a refused blank entry still writes.** On a
/// run with no record, `journal` starts the record and then refuses the entry,
/// and the answer says nothing about that write.
#[tokio::test]
async fn a_refused_blank_entry_still_starts_the_record() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    let before = story.log_events().await;
    let answer = one.refusal_body("journal", json!({"entry": "  "})).await;
    assert_eq!(answer["refusal_code"], "InvalidEntry", "{answer}");
    assert_ne!(before, story.log_events().await, "{answer}");
}

/// **A wrong code is counted**, so this refusal writes and is no row of the
/// table: the table holds that the log gains nothing.
#[tokio::test]
async fn a_wrong_code_is_counted_and_refused() {
    let (story, one) = Story::begin_with_session("bot:otto").await;
    // Booted before the first write: a later boot is offered the first run.
    let two = story.session().await;
    one.call(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "source": "user-named", "root": true}),
    )
    .await;
    one.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who runs this",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    let asked = two
        .attempt(
            "start_here",
            json!({"bot": "otto", "ask_for_code": true, "sid": null}),
        )
        .await;
    let challenge = asked["challenge"]["handle"].clone();
    let answer = two
        .refusal_body(
            "start_here",
            json!({"bot": "otto", "challenge": challenge, "code": "gamma", "sid": null}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "VerifyCode", "{answer}");
    assert_eq!(answer["fix_by"], "change", "{answer}");
    assert_eq!(answer["wrote"], true, "{answer}");
    carries(&answer, Some(challenge), &[]);
}
