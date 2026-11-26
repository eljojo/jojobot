//! A shelf containing a merge survivor is served whole from the claims State,
//! even when the old store's copy of that record cannot be read.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_recall_over_a_kind_serves_the_merge_survivor_from_the_state() {
    let (story, store) = Story::begin_over_a_store_that_can_go_away_over_the_fake("bot:otto").await;
    let s = story.session().await;
    s.add("work:omega", "Mow the lawn").await;

    // ── nothing is damaged: the card comes back, and no `unreadable` key ─────
    let whole = s.call("recall", json!({"kind": "work"})).await.json();
    assert_eq!(
        whole["objects"].as_array().map(Vec::len),
        Some(1),
        "{whole}"
    );
    assert!(whole.get("unreadable").is_none(), "{whole}");

    // The old store's damaged copy is no longer a source for this memory read.
    s.add("work:sigma", "Paint the fence").await;
    s.add("work:tau", "Rake the leaves").await;
    s.call(
        "merge_entities",
        json!({"duplicate": "work:tau", "survivor": "work:sigma",
               "reason": "one card under two names"}),
    )
    .await;
    store.damages_the_record_of("work:sigma");
    let whole = s.call("recall", json!({"kind": "work"})).await.json();
    let handles: Vec<&str> = whole["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .filter_map(|object| object["id"].as_str())
        .collect();
    assert_eq!(handles, ["work:omega", "work:sigma"], "{whole}");
    assert!(whole.get("unreadable").is_none(), "{whole}");

    s.wrap("read a shelf with a merge survivor").await;
}
