//! "That was never true. Take it back, and tell me what it leaves behind."
//!
//! What `retract` answers, and what a later read shows, before and after a
//! restart.

use serde_json::{Value, json};

use super::dsl::{Session, Story};
use super::list_ticks::read_states;
use super::lists::{a_list_on_the_trip, add_entry, read_back};

async fn written(s: &Session, args: Value) -> String {
    s.call("capture", args).await.field("address")
}

async fn taken_back(s: &Session, address: &str, reason: Value) -> Value {
    let mut args = json!({"address": address});
    if !reason.is_null() {
        args["reason"] = reason;
    }
    s.call("retract", args).await.json()
}

async fn object(s: &Session, args: Value) -> Value {
    s.call("recall", args).await.json()["objects"][0].clone()
}

fn addresses(object: &Value) -> Vec<String> {
    object["facts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|fact| fact["address"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// Both rows come back, with what rests on the claim. The thing goes back to the
/// earlier value of a shared key, and all of it holds after a restart.
#[tokio::test]
async fn a_retraction_answers_with_both_rows_and_what_rests_on_the_claim() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    let first = written(
        &s,
        json!({"subject": "thing:alpha", "content": "measured", "provenance": "testimony",
               "sets": {"pot": "clay"}}),
    )
    .await;
    let second = written(
        &s,
        json!({"subject": "thing:alpha", "content": "repotted", "provenance": "testimony",
               "sets": {"pot": "glass"}}),
    )
    .await;
    let resting = written(
        &s,
        json!({"subject": "thing:alpha", "content": "wants less water",
               "provenance": "inference", "derived_from": second}),
    )
    .await;

    let receipt = taken_back(&s, &second, json!("zebrafish was another plant")).await;

    assert_eq!(receipt["retracted"]["address"], second, "{receipt}");
    assert_eq!(receipt["retracted"]["status"], "archived", "{receipt}");
    assert_eq!(receipt["retracted"]["content"], "repotted", "{receipt}");
    let account = receipt["retraction"]["address"]
        .as_str()
        .unwrap_or_else(|| panic!("the retraction has an address: {receipt}"))
        .to_string();
    assert_ne!(account, second, "{receipt}");
    assert_eq!(
        receipt["retraction"]["content"], "zebrafish was another plant",
        "{receipt}"
    );
    assert_eq!(receipt["retraction"]["status"], "active", "{receipt}");
    assert_eq!(
        receipt["retraction"]["provenance"], "inference",
        "{receipt}"
    );
    assert_eq!(
        receipt["retraction"]["fields"]["retracts"], second,
        "{receipt}"
    );
    assert_eq!(
        receipt["built_on_this"],
        json!([{"address": resting, "subject": "thing:alpha",
                "content": "wants less water", "status": "active"}]),
        "{receipt}"
    );
    // The key went back to the earlier value, so nothing left the thing.
    assert_eq!(receipt["left_the_thing"], json!([]), "{receipt}");
    let changed = receipt["changed"].to_string();
    assert!(changed.contains(&second), "{receipt}");
    assert!(changed.contains(&account), "{receipt}");
    assert!(
        receipt["postcondition"]
            .as_str()
            .is_some_and(|line| line.contains(&second) && line.contains('1')),
        "{receipt}"
    );

    let restarted = story.restarted().await;
    let after = restarted.as_bot("bot:otto").await;
    for s in [&s, &after] {
        let standing = object(
            s,
            json!({"subject": "thing:alpha", "facts": true, "status": "active", "reship": true}),
        )
        .await;
        let held = addresses(&standing);
        assert!(!held.contains(&second), "{standing}");
        assert!(
            held.contains(&first) && held.contains(&account),
            "{standing}"
        );
        assert!(held.contains(&resting), "{standing}");
        assert_eq!(standing["fields"]["pot"], "clay", "{standing}");

        let retired = object(
            s,
            json!({"subject": "thing:alpha", "facts": true, "status": "archived", "reship": true}),
        )
        .await;
        assert_eq!(addresses(&retired), vec![second.clone()], "{retired}");

        let history = object(s, json!({"history_record": second})).await;
        let writes = &history["record_history"]["writes"];
        assert_eq!(history["record_history"]["count"], 2, "{history}");
        assert_eq!(writes[1]["status"], "archived", "{history}");
        assert_eq!(writes[1]["content"], "repotted", "{history}");

        let found = s.call("search", json!({"query": "zebrafish"})).await;
        found.says(&account);
    }
}

/// No reason and a blank reason write the same account, dated to the day the run
/// is in.
#[tokio::test]
async fn a_retraction_with_no_reason_says_so_and_takes_the_runs_day() {
    let story = Story::begin("bot:otto").await;
    let s = story.session_on("2026-04-14", None).await;
    s.add("thing:beta", "Beta").await;
    let first = s.fact("thing:beta", "is red").await;
    let second = s.fact("thing:beta", "is round").await;

    let silent = taken_back(&s, &first, Value::Null).await;
    let blank = taken_back(&s, &second, json!("   ")).await;

    let line = silent["retraction"]["content"].as_str().unwrap_or_default();
    assert!(line.contains("reason"), "{silent}");
    assert_eq!(blank["retraction"]["content"], line, "{blank}");
    assert_eq!(silent["built_on_this"], json!([]), "{silent}");
    assert_eq!(
        silent["retraction"]["recorded_at"], "2026-04-14",
        "{silent}"
    );
}

/// A key that only the retracted claim set leaves the thing, also after a restart.
#[tokio::test]
async fn a_key_only_the_retracted_claim_set_stays_off_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    written(
        &s,
        json!({"subject": "thing:gamma", "content": "measured", "provenance": "testimony",
               "sets": {"height": "short"}}),
    )
    .await;
    let potted = written(
        &s,
        json!({"subject": "thing:gamma", "content": "potted", "provenance": "testimony",
               "sets": {"pot": "glass"}}),
    )
    .await;

    let receipt = taken_back(&s, &potted, json!("wrong one")).await;
    assert_eq!(receipt["left_the_thing"], json!(["pot"]), "{receipt}");

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:otto").await;
    let thing = object(&s, json!({"subject": "thing:gamma"})).await;
    assert_eq!(thing["fields"]["height"], "short", "{thing}");
    assert!(thing["fields"].get("pot").is_none(), "{thing}");
}

/// Retracting a tick opens the entry again, and retracting an entry takes it off
/// the list.
#[tokio::test]
async fn retracting_a_tick_reopens_the_entry_and_retracting_an_entry_removes_it() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let tent = add_entry(&s, "list:packing", "tent", None).await;
    let stove = add_entry(&s, "list:packing", "stove", None).await;
    let tick = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "packed", "provenance": "testimony",
                   "tick": {"entry": tent, "act": "done"}}),
        )
        .await
        .field("address");
    assert_eq!(
        read_states(&s, "list:packing").await,
        ["stove:open", "tent:done"]
    );

    taken_back(&s, &tick, json!("not packed yet")).await;
    assert_eq!(
        read_states(&s, "list:packing").await,
        ["tent:open", "stove:open"]
    );

    taken_back(&s, &stove, json!("no stove")).await;
    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:gamma").await;
    assert_eq!(read_back(&s, "list:packing").await, ["tent"]);
}

/// A reason that names a thing follows that thing through a rename.
#[tokio::test]
async fn a_thing_named_in_the_reason_is_served_under_its_handle_today() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:delta", "Delta").await;
    s.add("person:epsilon", "Epsilon").await;
    let claim = s.fact("thing:delta", "is on loan").await;

    let receipt = taken_back(&s, &claim, json!("@person:epsilon never had it")).await;
    let account = receipt["retraction"]["address"]
        .as_str()
        .unwrap_or_else(|| panic!("the retraction has an address: {receipt}"))
        .to_string();
    s.call(
        "rename_entity",
        json!({"handle": "person:epsilon", "to": "person:zeta"}),
    )
    .await;

    let restarted = story.restarted().await;
    let s = restarted.as_bot("bot:otto").await;
    let read = s
        .call("recall", json!({"subject": "thing:delta", "facts": true}))
        .await;
    read.claim(&account).says("@person:zeta never had it");
}

/// The claim keeps its edge, so a walk along it still arrives, marked as taken
/// back.
#[tokio::test]
async fn a_walk_along_a_retracted_edge_arrives_and_says_it_was_taken_back() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:eta", "Eta").await;
    s.add("place:theta", "Theta").await;
    let lives = written(
        &s,
        json!({"subject": "person:eta", "content": "lives there", "provenance": "testimony",
               "shape": "location", "object": "place:theta"}),
    )
    .await;
    let walk = json!({"subject": "place:theta",
                      "follow": {"shape": "location", "direction": "in"}, "reship": true});
    let before = object(&s, walk.clone()).await;
    assert_eq!(before["connected"][0]["id"], "person:eta", "{before}");
    assert!(
        before["connected"][0]["via"].get("retracted").is_none(),
        "{before}"
    );

    let receipt = taken_back(&s, &lives, json!("never moved there")).await;
    assert_eq!(
        receipt["retracted"]["edge"]["object"], "place:theta",
        "{receipt}"
    );

    let after = object(&s, walk).await;
    assert_eq!(after["connected"][0]["id"], "person:eta", "{after}");
    assert!(
        after["connected"][0]["via"].get("retracted").is_some(),
        "{after}"
    );
}
