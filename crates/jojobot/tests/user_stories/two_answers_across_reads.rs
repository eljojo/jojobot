//! Compare answers that reach the same record through different served reads.

use serde_json::{Value, json};

use super::dsl::Story;

fn has_object(answer: &Value, id: &str) -> bool {
    answer["objects"]
        .as_array()
        .is_some_and(|objects| objects.iter().any(|object| object["id"] == id))
}

#[tokio::test]
async fn two_answers_view_filter_receipt_agrees_with_recall() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:delta", "Delta").await;
    s.add("view:omega", "Omega").await;
    for (subject, colour) in [("thing:gamma", "vermilion"), ("thing:delta", "ochre")] {
        s.call(
            "capture",
            json!({"subject": subject, "content": colour, "sets": {"colour": colour}}),
        )
        .await;
    }
    let receipt = s
        .call(
            "capture",
            json!({
                "subject": "view:omega", "content": "find the vermilion thing",
                "sets": {"key": "colour", "value": "vermilion"}
            }),
        )
        .await
        .json();
    let read = s.call("recall", json!({"view": "omega"})).await.json();
    assert!(has_object(&read, "thing:gamma"), "{read}");
    assert!(!has_object(&read, "thing:delta"), "{read}");
    assert!(receipt["narrows_nothing_note"].is_null(), "{receipt}");
}

#[tokio::test]
async fn two_answers_capture_on_a_broad_view_names_the_refusal() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("view:omega", "Omega").await;
    let receipt = s
        .call(
            "capture",
            json!({
                "subject": "view:omega", "content": "show the claims",
                "sets": {"shows": "facts"}
            }),
        )
        .await
        .json();
    let read = s.refused("recall", json!({"view": "omega"})).await.json();
    assert_eq!(read["refusal_code"], "ViewNarrowsNothing", "{read}");
    let note = receipt["narrows_nothing_note"].as_str().unwrap_or_default();
    assert!(
        !note.trim().is_empty() && !note.contains(['\n', '\r']) && !note.contains("  "),
        "{receipt}"
    );
    assert!(note.contains("refused"), "{receipt}");
}

/// A root whose claim names a damaged thing stands among the roots of both reads, and so does
/// the damaged thing itself.
#[tokio::test]
async fn two_answers_homepage_lists_a_root_that_names_a_damaged_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("project:alpha", "Alpha").await;
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:theta", "Theta").await;
    s.fact_about("project:alpha", "needs the wheel", "about", "thing:gamma")
        .await;
    story.merge_loop("thing:gamma", "thing:theta").await;

    let roots = s.call("recall", json!({"roots": true})).await.json();
    let home = story.follow("/").await;
    let listed = home.section("roots");
    for root in ["project:alpha", "thing:gamma", "thing:theta"] {
        assert!(has_object(&roots, root), "{roots}");
        listed.says(root);
    }
}

#[tokio::test]
async fn two_answers_live_child_of_archived_parent_appears_at_root() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:alpha", "Alpha").await;
    s.call(
        "add_entity",
        json!({
            "kind": "thing", "handle": "gamma", "name": "Gamma",
            "parent": "topic:alpha", "source": "fixture"
        }),
    )
    .await;
    s.call(
        "archive_entity",
        json!({"handle": "topic:alpha", "reason": "closed"}),
    )
    .await;
    let roots = s.call("recall", json!({"roots": true})).await.json();
    assert!(has_object(&roots, "thing:gamma"), "{roots}");
    assert!(!has_object(&roots, "topic:alpha"), "{roots}");
    story.follow("/").await.section("roots").says("thing:gamma");
}
