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
