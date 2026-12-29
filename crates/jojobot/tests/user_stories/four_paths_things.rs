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

/// A status word of one's own, while the record that explains the words is damaged, lands and
/// is told to be unknown, as over a record that is whole; a word written on the damaged
/// record itself is refused and nothing of it is saved.
#[tokio::test]
async fn four_paths_an_own_status_word_lands_over_a_damaged_instance_record() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("work:gamma", "Gamma").await;
    s.add("topic:theta", "Theta").await;
    story.merge_loop("topic:instance", "topic:theta").await;
    let told = s
        .call(
            "capture",
            json!({"subject": "work:gamma", "content": "parked for now",
                   "sets": {"status": "parked"}}),
        )
        .await
        .json();
    assert!(told.get("status_word_note").is_some(), "{told}");
    s.refused(
        "capture",
        json!({"subject": "topic:instance", "content": "parked is done here",
               "sets": {"status_word/parked": "done"}}),
    )
    .await;
    let holds = async |handle: &str| {
        let read = s.call("recall", json!({"subject": handle})).await.json();
        read["objects"][0]["fields"].clone()
    };
    assert_eq!(holds("work:gamma").await["status"], "parked");
    let words = holds("topic:instance").await;
    assert!(words.get("status_word/parked").is_none(), "{words}");
}
