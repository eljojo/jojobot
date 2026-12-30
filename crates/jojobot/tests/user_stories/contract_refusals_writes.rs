//! **This file is a contract, not a story.** The refusals about a rename, a
//! merge and the guarded keys of a thing, each got by a call from outside. The
//! shape of a row is in `contract_refusal_table`.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, carries, check, first};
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

fn add(kind: &str, slug: &str, name: &str) -> Call {
    first(
        "add_entity",
        json!({"kind": kind, "handle": slug, "name": name,
               "source": "user-named", "root": true}),
    )
}

fn sets(subject: &str, sets: Value) -> Call {
    first(
        "capture",
        json!({"subject": subject, "content": "it is so", "sets": sets}),
    )
}

fn a_person_who_is_the_operator() -> Vec<Call> {
    vec![
        add("person", "milhouse", "Milhouse"),
        sets("topic:instance", json!({"operator": "person:milhouse"})),
    ]
}

fn rename(from: &str, to: &str) -> Call {
    first("rename_entity", json!({"handle": from, "to": to}))
}

fn merge(duplicate: &str, survivor: &str) -> Call {
    first(
        "merge_entities",
        json!({"duplicate": duplicate, "survivor": survivor}),
    )
}

fn write_rows() -> Vec<Row> {
    vec![
        row(
            "RenameWouldUnseatTheOperator",
            a_person_who_is_the_operator(),
            rename("person:milhouse", "thing:gamma"),
            Some(json!("thing:gamma")),
        ),
        row(
            "MergeWouldUnseatTheOperator",
            vec![
                add("person", "milhouse", "Milhouse"),
                add("person", "marge", "Marge"),
                sets("topic:instance", json!({"operator": "person:milhouse"})),
            ],
            merge("person:milhouse", "person:marge"),
            Some(json!("person:marge")),
        ),
        row(
            "MailboxRenameWouldChangeWhoMayRead",
            vec![
                add("bot", "marge", "Marge"),
                first(
                    "post_message",
                    json!({"to": "bot:marge", "body": "the flue is cold"}),
                ),
            ],
            rename("bot:marge", "person:marge"),
            Some(json!("person:marge")),
        ),
        row(
            "MergeWouldChangeWhoMayReadMail",
            vec![
                add("bot", "marge", "Marge"),
                add("thing", "gamma", "Gamma"),
                first(
                    "post_message",
                    json!({"to": "bot:marge", "body": "the flue is cold"}),
                ),
            ],
            merge("bot:marge", "thing:gamma"),
            Some(json!("thing:gamma")),
        ),
        row(
            "BreaksFit",
            vec![
                add("thing", "gamma", "Gamma"),
                first(
                    "add_entity",
                    json!({"kind": "promise", "handle": "theta", "name": "Theta",
                           "source": "user-named", "parent": "thing:gamma",
                           "sets": {"promised_by": "2026-11-01"}}),
                ),
            ],
            sets("promise:theta", json!({"promised_by": ""})),
            Some(json!("")),
        ),
        row(
            "BreaksSchedule",
            vec![
                add("thing", "gamma", "Gamma"),
                first(
                    "add_entity",
                    json!({"kind": "rhythm", "handle": "theta", "name": "Theta",
                           "source": "user-named", "parent": "thing:gamma",
                           "sets": {"cadence_days": "7", "advances_from": "check_in_date"}}),
                ),
            ],
            sets("rhythm:theta", json!({"cadence_days": ""})),
            Some(json!("")),
        ),
        row(
            "UnmetNeeds",
            vec![
                add("project", "gamma", "Gamma"),
                add("project", "theta", "Theta"),
                sets("project:theta", json!({"depends_on": "project:gamma"})),
            ],
            sets("project:theta", json!({"status": "done"})),
            Some(json!("")),
        ),
        row(
            "ViewNarrowsNothing",
            vec![add("view", "gamma", "Gamma")],
            first("recall", json!({"view": "gamma"})),
            Some(json!("view:gamma")),
        ),
        row(
            "RefusalForFoldMoves",
            vec![
                add("thing", "gamma", "Gamma"),
                sets("thing:gamma", json!({"visits": "3"})),
                sets("thing:gamma", json!({"visits": "5"})),
            ],
            first(
                "declare_type",
                json!({"name": "rota",
                       "fields": [{"key": "visits", "holds": "number", "folds": "sum"}]}),
            ),
            Some(json!("type:rota")),
        ),
        row(
            "RoleFieldGuarded",
            vec![add("role", "gamma", "Gamma")],
            sets("role:gamma", json!({"holder": "bot:otto"})),
            Some(json!("holder")),
        ),
        row(
            "ChallengeIssued",
            vec![],
            sets("challenge:gamma", json!({"colour": "red"})),
            Some(json!("challenge:gamma")),
        ),
        row(
            "VoucherIssued",
            vec![],
            sets("voucher:gamma", json!({"colour": "red"})),
            Some(json!("voucher:gamma")),
        ),
        row(
            "MergeCarriesGuardedKeys",
            vec![
                add("topic", "gamma", "Gamma"),
                add("thread", "theta", "Theta"),
                sets("topic:gamma", json!({"thought_capacity": "9"})),
                sets("thread:theta", json!({"mood": "calm"})),
            ],
            merge("topic:gamma", "thread:theta"),
            Some(json!("topic:gamma")),
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_write_answers_from_outside() {
    check(write_rows()).await;
}

/// **Only the assistant writes `reports_to`**, so the loop needs a story of its
/// own that boots as the assistant, and is no row of the table.
#[tokio::test]
async fn a_loop_in_the_chart_is_refused() {
    let story = Story::begin("bot:otto").await;
    let assistant = story.as_bot("bot:assistant").await;
    for (slug, name) in [("gamma", "Gamma"), ("theta", "Theta")] {
        assistant
            .call(
                "add_entity",
                json!({"kind": "bot", "handle": slug, "name": name,
                       "source": "user-named", "root": true}),
            )
            .await;
    }
    assistant
        .call(
            "capture",
            json!({"subject": "bot:gamma", "content": "it is so",
                   "sets": {"reports_to": "bot:theta"}}),
        )
        .await;
    let before = story.log_events().await;
    let answer = assistant
        .refusal_body(
            "capture",
            json!({"subject": "bot:theta", "content": "it is so",
                   "sets": {"reports_to": "bot:gamma"}}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "ChartCycle", "{answer}");
    carries(&answer, Some(json!("bot:theta")), &[]);
    assert_eq!(answer["fix_by"], "change", "{answer}");
    assert_eq!(answer["wrote"], false, "{answer}");
    assert_eq!(before, story.log_events().await, "{answer}");
}
