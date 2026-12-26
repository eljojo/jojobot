//! **This file is a contract, not a story.** The refusals about facts and things,
//! each got by a call from outside. The shape of a row is in
//! `contract_refusal_table`.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, second};

fn thing(handle: &str, name: &str) -> Call {
    first(
        "add_entity",
        json!({"kind": "thing", "handle": handle, "name": name,
               "source": "user-named", "root": true}),
    )
}

fn gamma() -> Call {
    thing("gamma", "Gamma")
}

fn theta() -> Call {
    thing("theta", "Theta")
}

/// The first claim on `thing:gamma`, an inference.
fn a_claim() -> Call {
    first(
        "capture",
        json!({"subject": "thing:gamma", "content": "the rigging holds"}),
    )
}

/// The same claim, backed by the operator.
fn a_testimony() -> Call {
    first(
        "capture",
        json!({"subject": "thing:gamma", "content": "the rigging holds",
               "provenance": "testimony"}),
    )
}

fn archived() -> Call {
    first(
        "archive_entity",
        json!({"handle": "thing:gamma", "reason": "sold"}),
    )
}

fn merged() -> Call {
    first(
        "merge_entities",
        json!({"duplicate": "thing:gamma", "survivor": "thing:theta"}),
    )
}

fn renamed() -> Call {
    first(
        "rename_entity",
        json!({"handle": "thing:gamma", "to": "thing:kettle"}),
    )
}

fn retracted() -> Call {
    first("retract", json!({"address": "thing:gamma#f1"}))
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

fn entity_rows() -> Vec<Row> {
    vec![
        row(
            "AlreadyArchived",
            vec![gamma(), archived()],
            archived(),
            Some(json!("thing:gamma")),
        ),
        row(
            "NotArchived",
            vec![gamma()],
            first(
                "archive_entity",
                json!({"handle": "thing:gamma", "reason": "back", "restore": true}),
            ),
            Some(json!("thing:gamma")),
        ),
        row(
            "NothingToMerge",
            vec![gamma()],
            first(
                "merge_entities",
                json!({"duplicate": "thing:gamma", "survivor": "thing:gamma"}),
            ),
            Some(json!("thing:gamma")),
        ),
        row(
            "AlreadyMerged",
            vec![gamma(), theta(), merged()],
            archived(),
            Some(json!("thing:gamma")),
        ),
        row(
            "NothingToRename",
            vec![gamma()],
            first(
                "rename_entity",
                json!({"handle": "thing:gamma", "to": "thing:gamma"}),
            ),
            Some(json!("thing:gamma")),
        ),
        row(
            "HandleMoved",
            vec![gamma(), renamed()],
            first(
                "rename_entity",
                json!({"handle": "thing:gamma", "to": "thing:theta"}),
            ),
            Some(json!("thing:gamma")),
        ),
        row(
            "MergeIntoDescendant",
            vec![
                gamma(),
                first(
                    "add_entity",
                    json!({"kind": "thing", "handle": "theta", "name": "Theta",
                           "source": "user-named", "parent": "thing:gamma"}),
                ),
            ],
            merged(),
            Some(json!("thing:gamma")),
        ),
        row(
            "DocumentMergedWithAThing",
            vec![
                gamma(),
                first(
                    "add_entity",
                    json!({"kind": "document", "handle": "kettle", "name": "Kettle",
                           "source": "user-named", "root": true}),
                ),
            ],
            first(
                "merge_entities",
                json!({"duplicate": "document:kettle", "survivor": "thing:gamma"}),
            ),
            Some(json!("document:kettle")),
        ),
        row(
            "SuppliedHandle",
            vec![],
            first(
                "archive_entity",
                json!({"handle": "view:ready", "reason": "unused"}),
            ),
            Some(json!("view:ready")),
        ),
        row(
            "InvalidEntity",
            vec![],
            first(
                "add_entity",
                json!({"kind": "thing", "handle": "gamma/1", "name": "Gamma",
                       "source": "user-named", "root": true}),
            ),
            None,
        ),
        row(
            "UnknownEntity",
            vec![gamma()],
            first("recall", json!({"subject": "thing:theta", "facts": true})),
            Some(json!("thing:theta")),
        ),
    ]
}

fn claim_rows() -> Vec<Row> {
    vec![
        row(
            "InvalidSubject",
            vec![],
            first(
                "capture",
                json!({"subject": "session:gamma", "content": "the rigging holds"}),
            ),
            None,
        ),
        row(
            "WeekOfUsageWritten",
            vec![],
            first(
                "capture",
                json!({"subject": "usage:gamma", "content": "the rigging holds"}),
            ),
            None,
        ),
        row(
            "InvalidFact",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "the rigging\nholds"}),
            ),
            None,
        ),
        row(
            "InvalidEdge",
            vec![gamma(), theta()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "the rigging holds",
                       "shape": "location", "object": "thing:theta"}),
            ),
            None,
        ),
        row(
            "UnsourcedObservation",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "the rigging holds",
                       "provenance": "observation"}),
            ),
            None,
        ),
        Row {
            fix_by: "person",
            ..row(
                "UnconfirmedPromotion",
                vec![gamma(), a_claim()],
                first(
                    "update_fact",
                    json!({"address": "thing:gamma#f1", "provenance": "testimony"}),
                ),
                None,
            )
        },
        row(
            "UnstatedProvenance",
            vec![
                gamma(),
                first(
                    "capture",
                    json!({"subject": "thing:gamma", "content": "the rigging holds",
                           "provenance": "observation",
                           "fields": {"read_from": "the log book"}}),
                ),
            ],
            second(
                "update_fact",
                json!({"address": "thing:gamma#f1", "content": "the rigging is slack"}),
            ),
            None,
        ),
        row(
            "TestimonyRewritten",
            vec![gamma(), a_testimony()],
            second(
                "update_fact",
                json!({"address": "thing:gamma#f1", "content": "the rigging is slack"}),
            ),
            Some(json!("thing:gamma#f1")),
        ),
        row(
            "UnreceiptedSettling",
            vec![gamma(), a_claim()],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f1", "standing": "settled"}),
            ),
            None,
        ),
        row(
            "ReceiptWithoutSettling",
            vec![gamma(), a_claim()],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f1", "receipt": {"check": "looked"}}),
            ),
            None,
        ),
        row(
            "InvalidAddress",
            vec![],
            first(
                "update_fact",
                json!({"address": "gamma", "content": "the rigging holds"}),
            ),
            None,
        ),
        row(
            "UnknownFact",
            vec![gamma(), a_claim()],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f9", "content": "the rigging holds"}),
            ),
            Some(json!("thing:gamma#f9")),
        ),
        row(
            "TextEditMatches",
            vec![gamma(), a_claim()],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f1", "field": "content",
                       "find": "anchor", "replace": "mast"}),
            ),
            Some(json!("thing:gamma#f1")),
        ),
        Row {
            fix_by: "retry",
            ..row(
                "StaleRevision",
                vec![gamma(), a_claim()],
                first(
                    "update_fact",
                    json!({"address": "thing:gamma#f1", "content": "the rigging is slack",
                           "expected_revision": 7}),
                ),
                Some(json!("thing:gamma#f1")),
            )
        },
        row(
            "AlreadyRetracted",
            vec![gamma(), a_claim(), retracted()],
            retracted(),
            Some(json!("thing:gamma#f1")),
        ),
        row(
            "NotRetractable",
            vec![gamma(), a_claim(), retracted()],
            first("retract", json!({"address": "thing:gamma#f2"})),
            Some(json!("thing:gamma#f2")),
        ),
        row(
            "KeyInOtherBag",
            vec![
                gamma(),
                first(
                    "capture",
                    json!({"subject": "thing:gamma", "content": "the rigging holds",
                           "sets": {"colour": "red"}}),
                ),
            ],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f1", "fields": {"colour": "blue"}}),
            ),
            None,
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_thing_answers_from_outside() {
    check(entity_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_a_claim_answers_from_outside() {
    check(claim_rows()).await;
}
