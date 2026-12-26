//! **This file is a contract, not a story.** The refusals that one verb gives
//! about its own call, each got by a call from outside. The shape of a row is in
//! `contract_refusal_table`.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first};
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
            Some(json!("view:zeta")),
        ),
        row(
            "CheckIn",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "it ran", "check_in": "ran"}),
            ),
            Some(json!("thing:gamma")),
        ),
        Row {
            candidates: &["thing:gamma"],
            ..row(
                "AddEntity",
                vec![],
                first(
                    "add_entity",
                    json!({"kind": "thing", "handle": "gamma", "name": "Gamma",
                       "source": "user-named", "parent": "thing:gamma"}),
                ),
                Some(json!("thing:gamma")),
            )
        },
        Row {
            candidates: &["thing:gamma"],
            ..row(
                "RenameEntity",
                vec![gamma()],
                first(
                    "rename_entity",
                    json!({"handle": "thing:gamma", "to": "thing:gamma", "parent": "thing:gamma"}),
                ),
                Some(json!("thing:gamma")),
            )
        },
        row(
            "UpdateEntity",
            vec![gamma()],
            first(
                "update_entity",
                json!({"handle": "thing:gamma", "reviewed": true}),
            ),
            Some(json!("thing:gamma")),
        ),
        row(
            "MarkReviewedInBulk",
            vec![gamma()],
            first(
                "update_entity",
                json!({"handle": "thing:gamma,thing:theta"}),
            ),
            Some(json!("thing:gamma,thing:theta")),
        ),
        // `RefusesAHandWrittenReviewStamp` (`memory/review.rs`) has no row: no
        // caller can get it. `capture`, `update_fact`, `add_entity` and
        // `update_entity` call `drop_read_keys` (`memory/placement_gate.rs`)
        // before the guard, and `copied_read_key` in the domain's
        // `memory/validation.rs` drops each key that the guard looks for.
        row(
            "RefusesAHandWrittenDueMoment",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "when it is due",
                       "sets": {"due_on": "2026-01-01"}}),
            ),
            Some(json!("thing:gamma")),
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_call_answers_from_outside() {
    check(call_rows()).await;
}

/// **Defect, pinned as it is today: a hand-written review stamp is dropped, not
/// refused.** The write lands without the key and does not say so.
#[tokio::test]
async fn a_hand_written_review_stamp_is_dropped_without_a_word() {
    let (_story, one) = Story::begin_with_session("bot:otto").await;
    one.add("thing:gamma", "Gamma").await;
    let answer = one
        .attempt(
            "capture",
            json!({"subject": "thing:gamma", "content": "looked at",
                   "sets": {"defragged_at": "2026-01-01T00:00:00Z", "colour": "green"}}),
        )
        .await;
    assert_ne!(answer["status"], "blocked", "{answer}");
    let held = one
        .call(
            "recall",
            json!({"subject": "thing:gamma", "keys": ["colour", "defragged_at"]}),
        )
        .await
        .json();
    let fields = &held["objects"][0]["fields"];
    assert_eq!(fields["colour"], "green", "{held}");
    assert!(fields.get("defragged_at").is_none(), "{held}");
}
