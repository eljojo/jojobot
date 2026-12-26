//! "Put all of that down, and tell me what you actually wrote."
//!
//! What `capture` answers, and what a later read shows, before and after a
//! restart.

use serde_json::{Value, json};

use super::dsl::{Session, Story};
use super::list_ticks::read_states;
use super::lists::{a_list_on_the_trip, add_entry, read_back};

async fn facts(s: &Session, subject: &str) -> Vec<Value> {
    s.call(
        "recall",
        json!({"subject": subject, "facts": true, "details": true, "reship": true}),
    )
    .await
    .json()["objects"][0]["facts"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn said<'a>(facts: &'a [Value], content: &str) -> &'a Value {
    facts
        .iter()
        .find(|fact| fact["content"] == content)
        .unwrap_or_else(|| panic!("no claim says {content:?}: {facts:?}"))
}

/// A check-in writes the caller's claim and a second claim holding the computed
/// schedule, derived from the first. Both are there after a restart.
#[tokio::test]
async fn a_check_in_leaves_the_computed_schedule_as_a_claim_of_its_own() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-08-10", None).await;
    s.add("thing:alpha", "Alpha").await;
    s.add_under("thing:alpha", "rhythm:beta", "Beta").await;
    s.call(
        "capture",
        json!({"subject": "rhythm:beta", "content": "weekly", "provenance": "testimony",
               "sets": {"cadence_days": "7", "counts_from": "2026-08-01",
                        "advances_from": "check_in_date"}}),
    )
    .await;
    let mine = s
        .call(
            "capture",
            json!({"subject": "rhythm:beta", "content": "the turn ran", "check_in": "ran",
                   "provenance": "testimony"}),
        )
        .await
        .field("address");

    let restarted = story.restarted().await;
    let s = restarted.session_on("2026-08-10", Some("new")).await;
    let claims = facts(&s, "rhythm:beta").await;
    let ran = said(&claims, "the turn ran");
    assert_eq!(ran["provenance"], "testimony", "{ran}");
    assert!(ran["sets"].get("due_on").is_none(), "{ran}");
    let computed = claims
        .iter()
        .find(|fact| {
            fact["derived_from"] == mine && fact["sets"]["engine_record"] == "check_in_schedule"
        })
        .unwrap_or_else(|| panic!("no schedule claim rests on {mine}: {claims:?}"));
    assert_eq!(computed["provenance"], "inference", "{computed}");
    assert_eq!(computed["sets"]["counts_from"], "2026-08-10", "{computed}");
    assert_eq!(computed["sets"]["due_on"], "2026-08-17", "{computed}");
}

/// A batch answers with the list, the count and each address by position. An
/// object entry carries its own details and edge and takes none of the call's;
/// a bare entry takes the call's.
#[tokio::test]
async fn a_batch_of_entries_answers_by_position_and_each_entry_keeps_its_own() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("place:epsilon", "Epsilon").await;

    let receipt = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
            "details": "for the weekend",
            "entries": [
                "tent",
                {"content": "stove", "details": "the small one",
                 "shape": "location", "object": "place:epsilon"},
                {"content": "rope"},
            ]}),
        )
        .await
        .json();
    assert_eq!(receipt["list"], "list:packing", "{receipt}");
    assert_eq!(receipt["count"], 3, "{receipt}");
    let rows = receipt["entries"].as_array().cloned().unwrap_or_default();
    let positions: Vec<i64> = rows.iter().filter_map(|r| r["position"].as_i64()).collect();
    assert_eq!(positions, [1, 2, 3], "{receipt}");
    let changed = receipt["changed"].to_string();
    for row in &rows {
        let address = row["address"].as_str().expect("an address each");
        assert!(changed.contains(address), "{receipt}");
    }

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:gamma").await;
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["tent", "stove", "rope"]
    );
    let claims = facts(&s, "list:packing").await;
    assert_eq!(said(&claims, "tent")["details"], "for the weekend");
    assert_eq!(said(&claims, "stove")["details"], "the small one");
    assert_eq!(said(&claims, "stove")["edge"]["object"], "place:epsilon");
    assert!(said(&claims, "rope").get("details").is_none(), "{claims:?}");
}

/// A batch of ticks names each record, its entry and its act. With no `content`
/// each record says the act.
#[tokio::test]
async fn a_batch_of_ticks_answers_with_each_record_and_its_entry() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let tent = add_entry(&s, "list:packing", "tent", None).await;
    let stove = add_entry(&s, "list:packing", "stove", None).await;

    let receipt = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
                   "ticks": [{"entry": tent, "act": "done"}, {"entry": stove, "act": "dropped"}]}),
        )
        .await
        .json();
    assert_eq!(receipt["count"], 2, "{receipt}");
    for (at, (entry, act)) in [(&tent, "done"), (&stove, "dropped")].iter().enumerate() {
        let row = &receipt["ticks"][at];
        assert_eq!(row["position"], at + 1, "{receipt}");
        assert_eq!(row["entry"], **entry, "{receipt}");
        assert_eq!(row["act"], *act, "{receipt}");
        assert!(row["record"].is_string(), "{receipt}");
    }
    let record = receipt["ticks"][0]["record"].clone();

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:gamma").await;
    let claims = facts(&s, "list:packing").await;
    let ticked = claims
        .iter()
        .find(|fact| fact["address"] == record)
        .unwrap_or_else(|| panic!("the tick record is not on the list: {claims:?}"));
    assert_eq!(ticked["content"], "done", "{ticked}");
    // A dropped entry leaves the list, and the done one stays.
    assert_eq!(read_states(&s, "list:packing").await, ["tent:done"]);
}

/// A batch resent after a restart under one `request_id` answers as a repeat
/// with the same rows.
#[tokio::test]
async fn a_batch_sent_again_after_a_restart_is_a_repeat() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let call = json!({"subject": "list:packing", "provenance": "testimony",
                      "entries": ["tent", "stove"], "request_id": "pack-once"});
    let first = s.call("capture", call.clone()).await.json();

    let restarted = story.restarted().await;
    let s = restarted.session_carried_from(&s).await;
    let again = s.call("capture", call).await.json();
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(again["entries"], first["entries"], "{again}");
    assert_eq!(read_back(&s, "list:packing").await, ["tent", "stove"]);
}

/// `after: "last"` places an entry at the end.
#[tokio::test]
async fn an_entry_placed_after_last_goes_to_the_end() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    add_entry(&s, "list:packing", "tent", None).await;
    add_entry(&s, "list:packing", "stove", Some("first")).await;
    add_entry(&s, "list:packing", "rope", Some("last")).await;
    assert_eq!(
        read_back(&s, "list:packing").await,
        ["stove", "tent", "rope"]
    );
}

/// The check behind a claim, the day it goes stale and a past-day note.
#[tokio::test]
async fn a_capture_keeps_its_receipt_and_says_when_it_is_already_stale() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-08-10", None).await;
    s.add("thing:gamma", "Gamma").await;
    let receipt = s
        .call(
            "capture",
            json!({"subject": "thing:gamma", "content": "was open", "provenance": "testimony",
                   "standing": "settled", "stale_after": "2026-08-01",
                   "receipt": {"check": "looked at the door"}}),
        )
        .await
        .json();
    assert!(receipt["stale_note"].is_string(), "{receipt}");

    let fresh = s
        .call(
            "capture",
            json!({"subject": "thing:gamma", "content": "was shut", "provenance": "testimony",
                   "stale_after": "2026-09-01"}),
        )
        .await
        .json();
    assert!(fresh.get("stale_note").is_none(), "{fresh}");

    let restarted = story.restarted().await;
    let s = restarted.session_on("2026-08-10", Some("new")).await;
    let claims = facts(&s, "thing:gamma").await;
    let open = said(&claims, "was open");
    assert_eq!(open["stale_after"], "2026-08-01", "{open}");
    assert!(
        open["receipt"].to_string().contains("looked at the door"),
        "{open}"
    );
}

/// A bare slug is read as a person, and the receipt says what it was filed
/// under.
#[tokio::test]
async fn a_bare_subject_is_answered_with_the_handle_it_was_filed_under() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:delta", "Delta").await;
    let receipt = s
        .call(
            "capture",
            json!({"subject": "delta", "content": "likes tea", "provenance": "testimony"}),
        )
        .await
        .json();
    assert!(
        receipt["derived"]["subject"]
            .to_string()
            .contains("person:delta"),
        "{receipt}"
    );
    assert_eq!(facts(&s, "person:delta").await.len(), 1);
}
