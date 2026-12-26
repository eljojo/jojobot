//! **This file is a contract, not a story.** The refusals that one verb gives
//! about its own call, each got by a call from outside. The shape of a row is in
//! `contract_refusal_table`.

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

fn gamma() -> Call {
    first(
        "add_entity",
        json!({"kind": "thing", "handle": "gamma", "name": "Gamma",
               "source": "user-named", "root": true}),
    )
}

fn call_rows() -> Vec<Row> {
    vec![
        row(
            "UnknownArgument",
            vec![],
            first("search", json!({"query": "kiln", "colour": "red"})),
            None,
        ),
        // The schema refuses the value before the verb runs, and names nobody.
        Row {
            fix_by: "",
            ..row(
                "InvalidArguments",
                vec![],
                first("recall", json!({"subject": 7})),
                None,
            )
        },
        row(
            "NoSuchView",
            vec![],
            first("recall", json!({"view": "zeta"})),
            None,
        ),
        row(
            "CheckIn",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "it ran", "check_in": "ran"}),
            ),
            None,
        ),
        row(
            "AddEntity",
            vec![],
            first(
                "add_entity",
                json!({"kind": "thing", "handle": "gamma", "name": "Gamma",
                       "source": "user-named", "parent": "thing:gamma"}),
            ),
            None,
        ),
        row(
            "RenameEntity",
            vec![gamma()],
            first(
                "rename_entity",
                json!({"handle": "thing:gamma", "to": "thing:gamma", "parent": "thing:gamma"}),
            ),
            None,
        ),
        row(
            "UpdateEntity",
            vec![gamma()],
            first(
                "update_entity",
                json!({"handle": "thing:gamma", "reviewed": true}),
            ),
            None,
        ),
        row(
            "MarkReviewedInBulk",
            vec![gamma()],
            first(
                "update_entity",
                json!({"handle": "thing:gamma,thing:theta"}),
            ),
            None,
        ),
        row(
            "RefusesAHandWrittenReviewStamp",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "looked over",
                       "sets": {"defragged_at": "2026-01-01T00:00:00Z"}}),
            ),
            None,
        ),
        row(
            "RefusesAHandWrittenDueMoment",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "when it is due",
                       "sets": {"due_on": "2026-01-01"}}),
            ),
            None,
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_call_answers_from_outside() {
    check(call_rows()).await;
}
