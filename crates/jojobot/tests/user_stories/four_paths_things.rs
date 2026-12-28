//! **What a caller sees when making and editing a thing.**

use serde_json::json;

use super::dsl::Story;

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

/// A status word of one's own, while the record that explains the words is damaged, is refused
/// and nothing is saved.
#[tokio::test]
async fn four_paths_an_own_status_word_is_refused_over_a_damaged_instance_record() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:gamma", "Gamma").await;
    s.add("topic:theta", "Theta").await;
    story.merge_loop("topic:instance", "topic:theta").await;
    s.refused(
        "capture",
        json!({"subject": "work:gamma", "content": "parked for now",
               "sets": {"status": "parked"}}),
    )
    .await;
    let read = s
        .call("recall", json!({"subject": "work:gamma", "facts": true}))
        .await
        .json();
    let thing = &read["objects"][0];
    assert_eq!(thing["facts"].as_array().map(Vec::len), Some(0), "{read}");
    assert!(thing["fields"].get("status").is_none(), "{read}");
}
