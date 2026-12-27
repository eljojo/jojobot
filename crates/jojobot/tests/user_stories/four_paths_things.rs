//! **What a caller sees when making and editing a thing**, asked where the four paths say they
//! answer differently on purpose. Each case states the answer this build gives.

use serde_json::json;

use super::dsl::{Session, Story};

async fn claims_of(s: &Session, handle: &str) -> usize {
    let read = s
        .call("recall", json!({"subject": handle, "facts": true}))
        .await
        .json();
    read["objects"][0]["facts"].as_array().map_or(0, Vec::len)
}

/// Marking the same things reviewed a second time teaches the lesson about editing a claim.
#[tokio::test]
async fn four_paths_a_bulk_review_mark_teaches() {
    let (story, dev) = Story::begin_with_session("bot:otto").await;
    dev.add("person:homer", "Homer").await;
    dev.add("person:bart", "Bart").await;
    let defrag = story.as_bot("bot:defrag").await;
    let mark = json!({"handle": "person:homer,person:bart", "reviewed": true});
    defrag.call("update_entity", mark.clone()).await;
    let again = defrag.call("update_entity", mark).await;
    assert!(!again.teachings().is_empty(), "{}", again.raw());
}

/// The same keys of a thing set again: the receipt says they reached the thing.
#[tokio::test]
async fn four_paths_setting_the_same_keys_again_says_they_reached_the_thing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    let set = json!({"handle": "thing:gamma", "sets": {"colour": "red"}});
    s.call("update_entity", set.clone()).await;
    let again = s.call("update_entity", set).await.json();
    assert!(again["reached_the_thing"].is_array(), "{again}");
}

/// The same keys set again with a new name beside them: how many claims the thing holds after.
#[tokio::test]
async fn four_paths_a_name_beside_the_same_keys_adds_a_claim() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    s.call(
        "update_entity",
        json!({"handle": "thing:gamma", "sets": {"colour": "red"}}),
    )
    .await;
    let before = claims_of(&s, "thing:gamma").await;
    s.call(
        "update_entity",
        json!({"handle": "thing:gamma", "name": "Gamma Ray", "sets": {"colour": "red"}}),
    )
    .await;
    assert_eq!(claims_of(&s, "thing:gamma").await, before + 1);
}

/// The receipt of a new name lists the names of a thing that was merged into this one.
#[tokio::test]
async fn four_paths_a_new_name_receipt_lists_merged_names() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:theta", "Theta").await;
    s.merge_entities("thing:theta", "thing:gamma", "one thing, two records", None)
        .await;
    let renamed = s
        .call(
            "update_entity",
            json!({"handle": "thing:gamma", "name": "Gamma Ray"}),
        )
        .await
        .json();
    assert!(renamed.to_string().contains("Theta"), "{renamed}");
}

/// A label sent as a property of a new thing: the refusal names `capture` and its `fields`.
#[tokio::test]
async fn four_paths_a_label_on_a_new_thing_is_sent_to_capture() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let refused = s
        .refused(
            "add_entity",
            json!({"kind": "thing", "handle": "thing:gamma", "name": "Gamma",
                   "source": "user-named", "sets": {"read_from": "a page"}}),
        )
        .await
        .json();
    let how = refused["how_to_proceed"].as_str().unwrap_or_default();
    assert!(how.contains("capture") && how.contains("fields"), "{how}");
}

/// A status word of one's own, while the record that explains the words is damaged, is saved.
#[tokio::test]
async fn four_paths_an_own_status_word_lands_over_a_damaged_instance_record() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:gamma", "Gamma").await;
    s.add("topic:theta", "Theta").await;
    story.merge_loop("topic:instance", "topic:theta").await;
    let landed = s
        .call(
            "capture",
            json!({"subject": "work:gamma", "content": "parked for now",
                   "sets": {"status": "parked"}}),
        )
        .await
        .json();
    assert_eq!(landed["success"], true, "{landed}");
}
