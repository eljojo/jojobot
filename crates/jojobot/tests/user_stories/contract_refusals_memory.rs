//! **This file is a contract, not a story.** The refusals about facts and things,
//! each got by a call from outside. The shape of a row is in
//! `contract_refusal_table`.

use serde_json::{Value, json};

use super::contract_refusal_table::{Call, Row, check, first, marge, second};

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
                    json!({"kind": "document", "handle": "theta", "name": "Theta",
                           "source": "user-named", "root": true}),
                ),
            ],
            first(
                "merge_entities",
                json!({"duplicate": "document:theta", "survivor": "thing:gamma"}),
            ),
            Some(json!("document:theta")),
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
            Some(json!("")),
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
            Some(json!("")),
        ),
        row(
            "WeekOfUsageWritten",
            vec![],
            first(
                "capture",
                json!({"subject": "usage:gamma", "content": "the rigging holds"}),
            ),
            Some(json!("usage:gamma")),
        ),
        row(
            "InvalidFact",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "the rigging\nholds"}),
            ),
            Some(json!("")),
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
            Some(json!("")),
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
                Some(json!("")),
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
            Some(json!("")),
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
            Some(json!("")),
        ),
        row(
            "ReceiptWithoutSettling",
            vec![gamma(), a_claim()],
            first(
                "update_fact",
                json!({"address": "thing:gamma#f1", "receipt": {"check": "looked"}}),
            ),
            Some(json!("")),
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
            Some(json!("colour")),
        ),
    ]
}

/// A thing under `topic:zeta`, which numbers what it holds.
fn member(handle: &str, name: &str, number: &str) -> Call {
    first(
        "add_entity",
        json!({"kind": "thing", "handle": handle, "name": name, "source": "user-named",
               "parent": "topic:zeta", "sets": {"number": number}}),
    )
}

fn numbering_topic() -> Call {
    first(
        "add_entity",
        json!({"kind": "topic", "handle": "zeta", "name": "Zeta", "source": "user-named",
               "root": true, "sets": {"numbers_by": "number"}}),
    )
}

/// A thought of `bot:otto` about `thing:gamma`.
fn a_thought(content: &str) -> Call {
    first(
        "capture",
        json!({"subject": "bot:otto", "content": content,
               "shape": "connection", "object": "thing:gamma"}),
    )
}

/// `bot:marge` sets one key on `bot:otto`, which `bot:otto` may not set itself.
fn marge_sets(key: &str, value: &str) -> Call {
    marge(
        "capture",
        json!({"subject": "bot:otto", "content": "the limit", "sets": {key: value}}),
    )
}

fn shape_rows() -> Vec<Row> {
    vec![
        row(
            "InvalidQuery",
            vec![],
            first("search", json!({})),
            Some(json!("")),
        ),
        row(
            "InvalidType",
            vec![],
            first("declare_type", json!({"name": "gadget", "fields": []})),
            Some(json!("")),
        ),
        row(
            "ShippedType",
            vec![],
            first(
                "declare_type",
                json!({"name": "rhythm", "fields": [{"key": "colour"}]}),
            ),
            Some(json!("rhythm")),
        ),
        row(
            "BreaksType",
            vec![],
            first(
                "add_entity",
                json!({"kind": "project", "handle": "zeta", "name": "Zeta",
                       "source": "user-named", "root": true, "sets": {"columns": "alpha"}}),
            ),
            Some(json!("")),
        ),
        row(
            "RemapsShippedWord",
            vec![],
            first(
                "add_entity",
                json!({"kind": "topic", "handle": "zeta", "name": "Zeta",
                       "source": "user-named", "root": true,
                       "sets": {"status_word/done": "next"}}),
            ),
            Some(json!("")),
        ),
        row(
            "NotANumber",
            vec![numbering_topic()],
            member("gamma", "Gamma", "alpha"),
            Some(json!("")),
        ),
        row(
            "NumberTaken",
            vec![numbering_topic(), member("gamma", "Gamma", "1")],
            member("theta", "Theta", "1"),
            Some(json!("")),
        ),
    ]
}

fn limit_rows() -> Vec<Row> {
    let long = "kiln ".repeat(60);
    vec![
        row(
            "KeyNotYours",
            vec![],
            first(
                "capture",
                json!({"subject": "bot:otto", "content": "the limit",
                       "sets": {"thought_capacity": "9"}}),
            ),
            Some(json!("bot:otto")),
        ),
        row(
            "ThoughtTooLong",
            vec![gamma(), marge_sets("thought_capacity", "3")],
            first(
                "capture",
                json!({"subject": "bot:otto", "content": long,
                       "shape": "connection", "object": "thing:gamma"}),
            ),
            Some(json!("bot:otto")),
        ),
        row(
            "RoomFull",
            vec![
                gamma(),
                marge_sets("thought_capacity", "1"),
                a_thought("the rigging holds"),
            ],
            a_thought("the sail is torn"),
            Some(json!("bot:otto")),
        ),
        row(
            "SeatsFull",
            vec![
                marge_sets("rule_seats", "1"),
                first(
                    "capture",
                    json!({"subject": "bot:otto", "content": "check the rigging",
                           "fields": {"starred": "true"}}),
                ),
            ],
            first(
                "capture",
                json!({"subject": "bot:otto", "content": "check the sail",
                       "fields": {"starred": "true"}}),
            ),
            Some(json!("bot:otto")),
        ),
        row(
            "OverCapacity",
            vec![
                first(
                    "add_entity",
                    json!({"kind": "thread", "handle": "zeta", "name": "Zeta",
                           "source": "user-named", "root": true}),
                ),
                first(
                    "capture",
                    json!({"subject": "thread:zeta", "content": "it leaks"}),
                ),
                first(
                    "capture",
                    json!({"subject": "thread:zeta", "content": "it was patched"}),
                ),
                first(
                    "capture",
                    json!({"subject": "thread:zeta", "content": "it leaks again"}),
                ),
            ],
            first(
                "capture",
                json!({"subject": "thread:zeta", "content": "it was replaced"}),
            ),
            Some(json!("thread:zeta")),
        ),
        row(
            "ClaimTooLarge",
            vec![gamma()],
            first(
                "capture",
                json!({"subject": "thing:gamma", "content": "the rigging holds",
                       "details": "kiln ".repeat(8000)}),
            ),
            Some(json!("thing:gamma")),
        ),
    ]
}

#[tokio::test]
async fn every_refusal_about_a_shape_answers_from_outside() {
    check(shape_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_a_limit_answers_from_outside() {
    check(limit_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_a_thing_answers_from_outside() {
    check(entity_rows()).await;
}

#[tokio::test]
async fn every_refusal_about_a_claim_answers_from_outside() {
    check(claim_rows()).await;
}
