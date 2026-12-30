//! "I put down two errands in one call, and one of them named somebody I know.
//! Why did the answer say nothing about it?"
//!
//! **A batch carries every note its items earned, once.** Each entry of a batch
//! is its own capture, and a capture can say, beside its receipt, that its words
//! also name a thing the session knows, or teach the rule a first claim of a
//! kind needs. Those notes are spent once per session, so a batch that kept only
//! the first item's would use up the rest and deliver none of them. And a batch
//! whose commit fails must spend nothing it did not deliver: the same call sent
//! again writes the whole group and delivers the notes it earned.

use serde_json::json;

use super::dsl::Story;
use super::lists::a_list_on_the_trip;

/// Two errands that name a known person: the note is on the receipt, once.
#[tokio::test]
async fn a_batch_carries_the_possible_subject_note_its_items_earned_once() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("person:homer", "Homer").await;

    let batch = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
                   "entries": ["call Homer", "email Homer"]}),
        )
        .await;
    let note = batch.json()["possible_subject_note"].clone();
    assert!(
        note.as_str()
            .is_some_and(|said| said.contains("person:homer")),
        "the receipt says the words also name person:homer: {}",
        batch.raw()
    );
    // Once: the second item named the same person, and the notes of the items are
    // kept apart by a blank line, so one note is one paragraph.
    assert_eq!(
        note.as_str().map(|said| said.split("\n\n").count()),
        Some(1),
        "the person is named by one note only: {}",
        batch.raw()
    );

    // The pair: a later call naming that person is not told again, because the batch
    // delivered the note it spent.
    let later = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
                   "content": "phone Homer again"}),
        )
        .await;
    assert!(
        later.json().get("possible_subject_note").is_none(),
        "{}",
        later.raw()
    );
}

/// Items that each earn a different teaching: every teaching rides, once.
#[tokio::test]
async fn a_batch_carries_every_teaching_its_items_earned_once() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("thing:kettle", "The Kettle").await;

    // The first item earns the rules every first claim earns; the second draws an
    // edge, which earns the rule about which side of an edge a claim sits on.
    let batch = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
                   "entries": ["tent",
                               {"content": "sharpen the axe", "shape": "about",
                                "object": "thing:kettle"},
                               "stove"]}),
        )
        .await;
    let first = batch.teachings().join("\n");
    for verb in ["update_fact", "archive", "retract"] {
        assert!(first.contains(verb), "{verb}: {}", batch.raw());
    }
    let direction = jojobot_mcp::CLAIM_DIRECTION_TEACHING;
    assert_eq!(
        batch
            .teachings()
            .iter()
            .filter(|line| line.as_str() == direction)
            .count(),
        1,
        "{}",
        batch.raw()
    );
}

/// A failed group spends no note. Its retry delivers the earned note once.
#[tokio::test]
async fn sealed_batch_story_a_failed_group_retry_delivers_its_unspent_note() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("person:homer", "Homer").await;
    s.add("thing:kettle", "The Kettle").await;
    let call = json!({"subject": "list:packing", "provenance": "testimony",
                      "request_id": "errands-1",
                      "entries": ["call Homer",
                                  {"content": "tell Homer about the axe", "shape": "about",
                                   "object": "thing:kettle"}]});
    story.fails_the_next_whole_commit();
    let refused = s.refused("capture", call.clone()).await.json();
    assert_eq!(refused["fix_by"], "retry", "{refused}");
    assert!(refused.get("possible_subject_note").is_none(), "{refused}");
    let held = s.recall("list:packing").await.json();
    assert!(
        held["objects"][0]["entries"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "{held}"
    );

    let finished = s.call("capture", call.clone()).await.json();
    assert_eq!(finished["count"], 2, "{finished}");
    assert!(finished.get("finished_a_cut_batch").is_none(), "{finished}");
    let note = finished["possible_subject_note"]
        .as_str()
        .expect("the earned note rides");
    assert!(note.contains("person:homer"), "{finished}");
    assert_eq!(note.split("\n\n").count(), 1, "{finished}");
    let repeated = s.call("capture", call).await.json();
    assert_eq!(repeated["repeat"], true, "{repeated}");
    assert_eq!(repeated["entries"], finished["entries"]);
    assert_eq!(
        repeated["possible_subject_note"],
        finished["possible_subject_note"]
    );
    let later = s
        .call(
            "capture",
            json!({"subject": "list:packing", "content": "phone Homer"}),
        )
        .await
        .json();
    assert!(later.get("possible_subject_note").is_none(), "{later}");
}

/// **A tight layer budget drops a batch's note whole, names it, and spends
/// nothing for it.** The core keeps all fifty entries. Restoring the normal
/// layer budget lets a later capture naming the person ship the still-owed note.
#[tokio::test]
async fn a_batch_too_big_for_the_budget_names_its_dropped_note_and_spends_nothing() {
    let (story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.add("person:homer", "Homer").await;
    s.past_first_contact().await;

    let setting = story.as_bot("bot:assistant").await;
    setting
        .event_with(
            "bot:gamma",
            "Use lean receipts",
            json!({"setting_token_saving": "on"}),
            &[],
        )
        .await;
    let words: Vec<String> = (1..=50)
        .map(|n| format!("call Homer about item {n}"))
        .collect();
    let batch = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony", "entries": words}),
        )
        .await;
    let batch = batch.json();
    assert_eq!(batch["count"], 50, "the batch landed whole: {batch}");
    assert!(
        batch.get("possible_subject_note").is_none(),
        "the note does not fit the tight layer budget: {batch}"
    );
    assert!(
        batch["left_out"]
            .to_string()
            .contains("possible_subject_note"),
        "the dropped note is named: {batch}"
    );

    setting
        .event_with(
            "bot:gamma",
            "Use normal receipts",
            json!({"setting_token_saving": "off"}),
            &[],
        )
        .await;
    let later = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony",
                   "content": "ring Homer again"}),
        )
        .await;
    assert!(
        later.json()["possible_subject_note"].is_string(),
        "nothing was spent for the dropped note: {}",
        later.raw()
    );
}

/// **A batch that names only some of its changes says how to read the rest**, in
/// a session that was already told how to read back a single claim.
#[tokio::test]
async fn a_long_batch_says_how_to_read_the_changes_it_leaves_out() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    s.past_first_contact().await;

    let words: Vec<String> = (1..=50).map(|n| format!("item {n}")).collect();
    let batch = s
        .call(
            "capture",
            json!({"subject": "list:packing", "provenance": "testimony", "entries": words}),
        )
        .await;
    let left_out = batch.json()["changed_left_out"].clone();
    assert!(left_out["count"].is_u64(), "{}", batch.raw());
    assert!(left_out["how_to_read"].is_string(), "{}", batch.raw());
}

/// Copied placement keys are named even when the entries were sent as a group.
#[tokio::test]
async fn a_batch_names_the_placement_keys_it_dropped() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let batch = s
        .call(
            "capture",
            json!({"subject":"list:packing",
        "fields":{"order":"n"}, "entries":["tent", "stove"]}),
        )
        .await
        .json();
    assert_eq!(batch["count"], 2, "{batch}");
    assert_eq!(batch["dropped_keys"], json!(["order"]), "{batch}");
    assert!(
        batch["dropped_keys_note"]
            .as_str()
            .is_some_and(|note| !note.trim().is_empty()
                && !note.contains('\n')
                && !note.contains("  ")),
        "{batch}"
    );
}
