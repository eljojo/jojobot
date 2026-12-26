//! "Fix that note, and tell me exactly what the fix did."
//!
//! What `update_fact` answers, and what a later read shows, before and after a
//! restart.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn written(s: &Session, subject: &str, content: &str, extra: Value) -> String {
    let mut args = json!({"subject": subject, "content": content, "provenance": "testimony"});
    for (key, value) in extra.as_object().into_iter().flatten() {
        args[key] = value.clone();
    }
    s.call("capture", args).await.field("address")
}

async fn edited(s: &Session, address: &str, extra: Value) -> Value {
    let mut args = json!({"address": address});
    for (key, value) in extra.as_object().into_iter().flatten() {
        args[key] = value.clone();
    }
    s.call("update_fact", args).await.json()
}

async fn claim(s: &Session, subject: &str, address: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": subject, "facts": true, "details": true, "reship": true}),
    )
    .await
    .claim(address)
    .json()
}

async fn held(s: &Session, subject: &str) -> Value {
    s.call("recall", json!({"subject": subject, "reship": true}))
        .await
        .json()["objects"][0]["fields"]
        .clone()
}

async fn writes_of(s: &Session, address: &str) -> i64 {
    s.call("recall", json!({"history_record": address, "reship": true}))
        .await
        .json()["objects"][0]["record_history"]["count"]
        .as_i64()
        .expect("a history counts its writes")
}

/// What the `changed` block says moved on one claim.
fn moved(receipt: &Value, address: &str) -> Vec<String> {
    receipt["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["on"] == address)
        .filter_map(|entry| entry["what"].as_array())
        .flatten()
        .filter_map(|what| what.as_str().map(str::to_string))
        .collect()
}

/// A key kept on the claim moves to the thing, the receipt names it, and the
/// thing still holds it after a restart.
#[tokio::test]
async fn a_key_moved_from_the_claim_to_its_settings_is_named_and_held() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    let address = written(
        &s,
        "thing:alpha",
        "painted",
        json!({"fields": {"shade": "teal"}}),
    )
    .await;
    assert!(held(&s, "thing:alpha").await.get("shade").is_none());

    let receipt = edited(&s, &address, json!({"sets": {"shade": "teal"}})).await;
    assert_eq!(receipt["moved_to_sets"], json!(["shade"]), "{receipt}");
    assert_eq!(receipt["reached_the_thing"], json!(["shade"]), "{receipt}");

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:otto").await;
    assert_eq!(held(&s, "thing:alpha").await["shade"], "teal");
}

/// `keep` writes the claim once more and changes nothing on it. The revision it
/// hands back guards the next edit, also after a restart.
#[tokio::test]
async fn keeping_a_claim_counts_a_write_and_the_revision_guards_across_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:beta", "Beta").await;
    let address = written(&s, "thing:beta", "is blue", json!({})).await;
    let before = claim(&s, "thing:beta", &address).await;

    let receipt = edited(&s, &address, json!({"keep": true})).await;
    assert_eq!(receipt["changed"], "nothing", "{receipt}");
    assert_eq!(receipt["revision"], 2, "{receipt}");
    assert_eq!(writes_of(&s, &address).await, 2);
    let after = claim(&s, "thing:beta", &address).await;
    for key in ["content", "provenance", "standing", "status", "recorded_at"] {
        assert_eq!(after[key], before[key], "{key}: {after}");
    }

    let restarted = story.restarted().await;
    let s = restarted.session_carried_from(&s).await;
    let stale = s
        .refused(
            "update_fact",
            json!({"address": address, "content": "is green", "expected_revision": 1}),
        )
        .await;
    stale.says("StaleRevision");
    let landed = edited(
        &s,
        &address,
        json!({"content": "is green", "expected_revision": 2}),
    )
    .await;
    assert_eq!(landed["revision"], 3, "{landed}");
    assert_eq!(
        claim(&s, "thing:beta", &address).await["content"],
        "is green"
    );
}

/// The same `request_id` after a restart answers as a repeat and writes nothing.
#[tokio::test]
async fn an_edit_sent_again_after_a_restart_is_a_repeat() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    let address = written(&s, "thing:gamma", "is small", json!({})).await;
    let call = json!({"content": "is large", "request_id": "grow-gamma"});
    let first = edited(&s, &address, call.clone()).await;
    assert!(first.get("repeat").is_none(), "{first}");

    let restarted = story.restarted().await;
    let s = restarted.session_carried_from(&s).await;
    let again = edited(&s, &address, call).await;
    assert_eq!(again["repeat"], true, "{again}");
    assert_eq!(writes_of(&s, &address).await, 2);
}

/// Each edit names what it moved on the claim.
#[tokio::test]
async fn the_changed_block_names_what_an_edit_moved() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:delta", "Delta").await;
    s.add("place:epsilon", "Epsilon").await;
    let address = written(&s, "thing:delta", "is stored", json!({})).await;

    let words = edited(&s, &address, json!({"content": "is stored upstairs"})).await;
    assert_eq!(moved(&words, &address), ["words"], "{words}");

    let edged = edited(
        &s,
        &address,
        json!({"shape": "location", "object": "place:epsilon"}),
    )
    .await;
    assert_eq!(moved(&edged, &address), ["edge"], "{edged}");
    assert_eq!(
        claim(&s, "thing:delta", &address).await["edge"],
        json!({"type": "location", "object": "place:epsilon"}),
    );

    let hedged = edited(&s, &address, json!({"standing": "open"})).await;
    assert_eq!(moved(&hedged, &address), ["standing"], "{hedged}");
    assert_eq!(claim(&s, "thing:delta", &address).await["standing"], "open");
}

/// A claim can be given a source claim and have it taken off again, and both hold
/// after a restart.
#[tokio::test]
async fn a_source_claim_is_set_and_taken_off() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:zeta", "Zeta").await;
    let source = written(&s, "thing:zeta", "weighs a lot", json!({})).await;
    let worked_out = written(&s, "thing:zeta", "needs two people", json!({})).await;
    let other = written(&s, "thing:zeta", "needs a trolley", json!({})).await;

    edited(&s, &worked_out, json!({"derived_from": source})).await;
    edited(&s, &other, json!({"derived_from": source})).await;
    edited(&s, &other, json!({"clear_derived_from": true})).await;

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:otto").await;
    assert_eq!(
        claim(&s, "thing:zeta", &worked_out).await["derived_from"],
        source
    );
    assert!(
        claim(&s, "thing:zeta", &other)
            .await
            .get("derived_from")
            .is_none()
    );
}

/// A long replacement is shown cut, with its full length and where it sits.
#[tokio::test]
async fn a_long_replacement_is_shown_cut_with_its_length_and_span() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:eta", "Eta").await;
    let address = written(&s, "thing:eta", "was here", json!({})).await;
    let long = "x".repeat(300);

    let receipt = edited(
        &s,
        &address,
        json!({"find": "here", "replace": long, "field": "content"}),
    )
    .await;
    let shown = &receipt["text_edit"];
    assert_eq!(shown["removed"], "here", "{receipt}");
    assert!(shown.get("removed_cut").is_none(), "{receipt}");
    assert_eq!(shown["inserted_cut"], true, "{receipt}");
    assert_eq!(shown["inserted_bytes"], 300, "{receipt}");
    assert_eq!(
        shown["inserted"].as_str().map(str::len),
        Some(240),
        "{receipt}"
    );
    assert_eq!(
        shown["changed_span"],
        json!({"start": 4, "end": 304}),
        "{receipt}"
    );
    assert_eq!(
        claim(&s, "thing:eta", &address).await["content"],
        format!("was {long}")
    );
}

/// Clearing part of a schedule warns that the rest still stands.
#[tokio::test]
async fn clearing_part_of_a_schedule_warns_about_what_is_left() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-08-10", None).await;
    s.add("thing:theta", "Theta").await;
    s.add_under("thing:theta", "rhythm:iota", "Iota").await;
    let address = s
        .call(
            "capture",
            json!({"subject": "rhythm:iota", "content": "the stored weekly schedule",
                   "provenance": "testimony",
                   "sets": {"cadence_days": "7", "counts_from": "2026-08-01"}}),
        )
        .await
        .field("address");

    let receipt = edited(&s, &address, json!({"clear_fields": ["cadence_days"]})).await;
    let warnings = receipt["warnings"].to_string();
    assert!(warnings.contains("counts_from"), "{receipt}");
    let fields = held(&s, "rhythm:iota").await;
    assert!(fields.get("cadence_days").is_none(), "{fields}");
    assert_eq!(fields["counts_from"], "2026-08-01", "{fields}");
}

/// Clearing a key on a claim that no longer backs its value leaves the thing as
/// it was.
#[tokio::test]
async fn clearing_an_overtaken_key_leaves_the_things_value() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:kappa", "Kappa").await;
    let older = written(
        &s,
        "thing:kappa",
        "was clay",
        json!({"sets": {"pot": "clay"}}),
    )
    .await;
    written(
        &s,
        "thing:kappa",
        "now glass",
        json!({"sets": {"pot": "glass"}}),
    )
    .await;

    let receipt = edited(&s, &older, json!({"clear_fields": ["pot"]})).await;
    assert!(receipt.get("left_the_thing").is_none(), "{receipt}");

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:otto").await;
    assert_eq!(held(&s, "thing:kappa").await["pot"], "glass");
}

/// A day sent on an edit that is not the run's day is named back.
#[tokio::test]
async fn a_recorded_day_other_than_the_runs_is_named_on_an_edit() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-04-14", None).await;
    s.add("thing:lambda", "Lambda").await;
    let address = written(&s, "thing:lambda", "arrived", json!({})).await;

    let receipt = edited(&s, &address, json!({"recorded_at": "2026-04-10"})).await;
    let note = receipt["recorded_at_note"].to_string();
    assert!(note.contains("2026-04-10"), "{receipt}");
    assert!(note.contains("2026-04-14"), "{receipt}");
    assert_eq!(
        claim(&s, "thing:lambda", &address).await["recorded_at"],
        "2026-04-10"
    );

    let same = edited(&s, &address, json!({"recorded_at": "2026-04-14"})).await;
    assert!(same.get("recorded_at_note").is_none(), "{same}");
}
