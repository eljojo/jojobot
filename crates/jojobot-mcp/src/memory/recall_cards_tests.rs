//! **What a read of a card handle that names nothing offers**: the work that holds the
//! number, and the current numbers of a collection that was renamed.

use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, guard};
use serde_json::json;

use crate::Jojobot;
use crate::harness::with_args;
use crate::harness::*;
use crate::memory::testing::*;

async fn missing_in_domain(
    reads: &jojobot_domain::log::claims::Reads,
    subject: &str,
) -> MemoryError {
    let now = reads.moment(jiff::Timestamp::now(), None).unwrap();
    now.thing(&EntityId(subject.into()))
        .err()
        .expect("nothing answers to it")
}

#[tokio::test]
async fn one_position_unknown_parent_offers_the_card_holder() {
    let reader = handler();
    ensure(&reader, "work:alpha").await;
    capture_ok(
        &reader,
        with_args(
            capture_args("work:alpha", "numbered card"),
            json!({"sets": {"card": "2742"}}),
        ),
    )
    .await;
    let answer = reader
        .call("recall", json!({"parent": "work:q-2742"}))
        .await
        .unwrap();
    let body = crate::harness::json_of(&answer);
    assert_eq!(body["candidates"][0]["handle"], "work:alpha", "{body}");
    assert_eq!(body["candidates"][0]["reason"], "card-number", "{body}");
    let advice = body["how_to_proceed"].as_str().unwrap();
    assert!(
        advice.contains("work:alpha") && advice.contains("2742"),
        "{body}"
    );
}

#[tokio::test]
async fn one_position_former_collection_miss_offers_current_numbers() {
    let reader = handler();
    ensure(&reader, "topic:alpha").await;
    capture_ok(
        &reader,
        with_args(
            capture_args("topic:alpha", "numbered collection"),
            json!({"sets": {"numbers_by": "number"}}),
        ),
    )
    .await;
    reader
        .writes
        .add_entity(NewEntity {
            parent: Some(EntityId("topic:alpha".into())),
            ..NewEntity::new(EntityId("work:beta".into()), "beta", "fixture")
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    capture_ok(
        &reader,
        with_args(
            capture_args("work:beta", "numbered member"),
            json!({"sets": {"number": "1"}}),
        ),
    )
    .await;
    reader
        .writes
        .rename_entity(
            &EntityId("topic:alpha".into()),
            &EntityId("topic:gamma".into()),
            None,
            jiff::civil::date(2026, 9, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let fields = reader
        .reads
        .fields(&EntityId("topic:gamma".into()))
        .unwrap();
    assert_eq!(fields.get("numbers_by").map(String::as_str), Some("number"));
    let answer = reader
        .call("recall", json!({"subject": "topic:alpha/9"}))
        .await
        .unwrap();
    let body = crate::harness::json_of(&answer);
    assert_eq!(body["candidates"][0]["handle"], "topic:gamma/1", "{body}");
    assert_eq!(body["candidates"][0]["reason"], "held-number", "{body}");
}

#[tokio::test]
async fn one_position_other_reads_do_not_add_card_offers() {
    let reader = handler();
    ensure(&reader, "work:alpha").await;
    capture_ok(
        &reader,
        with_args(
            capture_args("work:alpha", "numbered card"),
            json!({"sets": {"card": "2742"}}),
        ),
    )
    .await;
    let answer = reader
        .call("capture", capture_args("work:q-2742", "new claim"))
        .await
        .unwrap();
    let body = crate::harness::json_of(&answer);
    assert_eq!(body["refusal_code"], "UnknownEntity", "{body}");
    assert!(
        body["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|candidate| candidate["reason"] != "card-number"),
        "{body}"
    );
    let error = reader
        .reads
        .fields(&EntityId("work:q-2742".into()))
        .unwrap_err();
    let MemoryError::UnknownEntity { nearest, .. } = error else {
        panic!("{error}")
    };
    assert!(
        nearest
            .iter()
            .all(|candidate| candidate.reason != guard::MatchReason::CardNumber),
        "{nearest:?}"
    );
}

#[tokio::test]
async fn one_position_unknown_card_candidates_come_from_the_domain() {
    let jojobot = handler();
    ensure(&jojobot, "work:alpha").await;
    capture_ok(
        &jojobot,
        with_args(
            capture_args("work:alpha", "numbered card"),
            json!({"sets": {"card": "2742"}}),
        ),
    )
    .await;
    let error = missing_in_domain(&jojobot.reads, "work:q-2742").await;
    let MemoryError::UnknownEntity { nearest, .. } = error else {
        panic!("{error}")
    };
    assert!(
        nearest
            .iter()
            .any(|candidate| candidate.handle.as_str() == "work:alpha"
                && candidate.reason == guard::MatchReason::CardNumber),
        "{nearest:?}"
    );
}

/// Put the card number 2742 on a work item, as a claim's field.
async fn holding_card_2742(jojobot: &Jojobot, handle: &str) {
    ensure(jojobot, handle).await;
    let sets = json!({"card": "2742"});
    capture_ok(
        jojobot,
        with_args(capture_args(handle, "numbered card"), json!({"sets": sets})),
    )
    .await;
}

/// What a recall of `subject` answers, found or refused.
async fn recalled_body(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
    let args = json!({"subject": subject});
    crate::harness::json_of(&jojobot.call("recall", args).await.unwrap())
}

#[tokio::test]
async fn one_position_an_existing_card_number_handle_reads_itself() {
    let jojobot = handler();
    holding_card_2742(&jojobot, "work:alpha").await;
    ensure(&jojobot, "work:q-2742").await;
    let exact = recalled_body(&jojobot, "work:q-2742").await;
    assert_eq!(exact["objects"][0]["id"], "work:q-2742", "{exact}");
}

#[tokio::test]
async fn one_position_an_archived_card_number_holder_is_not_suggested() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    holding_card_2742(&jojobot, "work:alpha").await;
    let before = recalled_body(&jojobot, "work:q-2742").await;
    assert_eq!(before["candidates"][0]["handle"], "work:alpha", "{before}");
    jojobot
        .call(
            "archive_entity",
            json!({"handle": "work:alpha","reason": "the item is retired","sid": sid}),
        )
        .await
        .expect("archive ok");
    let held = recalled_body(&jojobot, "work:alpha").await;
    assert!(held["objects"][0]["archived"].is_object(), "{held}");
    assert_eq!(held["objects"][0]["fields"]["card"], "2742", "{held}");
    let after = recalled_body(&jojobot, "work:q-2742").await;
    assert!(
        after["candidates"]
            .as_array()
            .expect("candidates")
            .iter()
            .all(|candidate| candidate["handle"] != "work:alpha"
                && candidate["reason"] != "card-number"),
        "{after}"
    );
}

#[tokio::test]
async fn one_position_live_card_number_holders_precede_ordinary_candidates() {
    let jojobot = handler();
    holding_card_2742(&jojobot, "work:alpha").await;
    holding_card_2742(&jojobot, "work:beta").await;
    ensure(&jojobot, "work:q-2743").await;
    let answer = recalled_body(&jojobot, "work:q-2742").await;
    let candidates = answer["candidates"].as_array().expect("candidates");
    let handles: Vec<_> = candidates
        .iter()
        .map(|candidate| candidate["handle"].as_str().expect("handle"))
        .collect();
    assert_eq!(
        handles,
        ["work:alpha", "work:beta", "work:q-2743"],
        "{answer}"
    );
    assert!(
        candidates[..2]
            .iter()
            .all(|candidate| candidate["reason"] == "card-number"),
        "{answer}"
    );
    assert_ne!(candidates[2]["reason"], "card-number", "{answer}");
}

#[tokio::test]
async fn one_position_card_miss_preserves_served_damage() {
    use jojobot_domain::log::{Event, claims::ClaimEvent};
    use std::sync::Arc;
    let healthy = handler();
    for handle in ["work:alpha", "work:beta"] {
        ensure(&healthy, handle).await;
    }
    let mut state = healthy.reads.at(Clone::clone).unwrap();
    let alpha = state.address_object("work:alpha").unwrap().clone();
    let beta = state.address_object("work:beta").unwrap().clone();
    for (folded, survivor) in [(alpha.clone(), beta.clone()), (beta, alpha)] {
        state.apply(&Event {
            event_kind: String::new(),
            meaning_version: 1,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            occurred_at: None,
            written_at: None,
            imported_source_time: None,
            payload: ClaimEvent::ObjectsMerged {
                folded,
                survivor,
                records: Vec::new(),
                writes: Vec::new(),
            },
        });
    }
    let reads = jojobot_domain::log::claims::Reads::new(
        Arc::new(std::sync::Mutex::new(state)),
        Arc::new(|| Ok(())),
    );
    let reader = healthy.with_reads(reads);
    for parent in [false, true] {
        let answer = reader
            .call("recall", json!({"subject": (!parent).then_some("work:q-2742"),"parent": parent.then_some("work:q-2742")}))
            .await;
        let named = json_of(&answer.expect("damage is named in the answer"));
        assert_eq!(named["unreadable"][0]["fix_by"], "person", "{named}");
    }
}
