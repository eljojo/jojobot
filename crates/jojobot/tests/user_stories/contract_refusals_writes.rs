//! **This file is a contract, not a story.** The refusals about a rename, a
//! merge and the guarded keys of a thing, each got by a call from outside. The
//! shape of a row is in `contract_refusal_table`.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first};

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
            None,
        ),
        row(
            "MailboxRenameWouldChangeWhoMayRead",
            vec![add("bot", "marge", "Marge")],
            rename("bot:marge", "person:marge"),
            None,
        ),
        row(
            "MailboxRenameWouldCollide",
            vec![add("bot", "gamma", "Gamma"), add("bot", "theta", "Theta")],
            rename("bot:gamma", "thing:theta"),
            None,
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
            None,
        ),
        row(
            "BreaksSchedule",
            vec![
                add("thing", "gamma", "Gamma"),
                first(
                    "add_entity",
                    json!({"kind": "rhythm", "handle": "theta", "name": "Theta",
                           "source": "user-named", "parent": "thing:gamma",
                           "sets": {"cadence_days": "7", "advances_from": "done"}}),
                ),
            ],
            sets("rhythm:theta", json!({"cadence_days": ""})),
            None,
        ),
        row(
            "UnmetNeeds",
            vec![
                add("project", "gamma", "Gamma"),
                add("project", "theta", "Theta"),
                sets("project:theta", json!({"depends_on": "project:gamma"})),
            ],
            sets("project:theta", json!({"status": "done"})),
            None,
        ),
        row(
            "ViewNarrowsNothing",
            vec![],
            add("view", "gamma", "Gamma"),
            None,
        ),
        row(
            "RoleFieldGuarded",
            vec![add("role", "gamma", "Gamma")],
            sets("role:gamma", json!({"holder": "bot:otto"})),
            None,
        ),
        row(
            "ChallengeIssued",
            vec![],
            sets("challenge:gamma", json!({"colour": "red"})),
            None,
        ),
        row(
            "VoucherIssued",
            vec![],
            sets("voucher:gamma", json!({"colour": "red"})),
            None,
        ),
        row(
            "MergeCarriesGuardedKeys",
            vec![
                add("bot", "gamma", "Gamma"),
                sets("bot:gamma", json!({"thought_capacity": "5"})),
            ],
            merge("bot:gamma", "bot:otto"),
            None,
        ),
        row(
            "ChartCycle",
            vec![
                add("bot", "gamma", "Gamma"),
                add("bot", "theta", "Theta"),
                sets("bot:gamma", json!({"reports_to": "bot:theta"})),
            ],
            sets("bot:theta", json!({"reports_to": "bot:gamma"})),
            None,
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_write_answers_from_outside() {
    check(write_rows()).await;
}
