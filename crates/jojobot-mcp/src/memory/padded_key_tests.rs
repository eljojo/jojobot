//! **A key with space around it is the key**, so every guard reads it as the key.

use super::testing::*;
use crate::harness::*;
use serde_json::{Value, json};

/// Whether the call was turned back and `subject` holds `claims` claims still.
async fn turned_back(verb: &str, arguments: Value, subject: &str, claims: usize) -> bool {
    let jojobot = handler();
    ensure(&jojobot, subject).await;
    for n in 0..claims {
        capture_ok(&jojobot, capture_args(subject, &format!("claim {n}"))).await;
    }
    let id = jojobot_domain::memory::EntityId(subject.into());
    let before = jojobot.reads.recall(&id).expect("reads");
    let refused = match jojobot.call(verb, arguments).await {
        Err(_) => true,
        Ok(answered) => json_of(&answered)["status"] == "blocked",
    };
    refused && jojobot.reads.recall(&id).expect("reads") == before
}

#[tokio::test]
async fn a_padded_overlay_key_meets_the_name_screen() {
    let sent = with_args(
        capture_args("person:alpha", "a claim"),
        json!({"sets": {"overlay_name ": "Sigma"}}),
    );
    assert!(turned_back("capture", sent, "person:alpha", 0).await);
    let edit = with_args(
        update_args("person:alpha#f1"),
        json!({"fields": {" overlay_name": "Sigma"}}),
    );
    assert!(turned_back("update_fact", edit, "person:alpha", 1).await);
}

#[tokio::test]
async fn a_padded_holder_key_meets_the_role_guard() {
    let sent = with_args(
        capture_args("role:alpha", "a claim"),
        json!({"sets": {"holder ": "bot:otto"}}),
    );
    assert!(turned_back("capture", sent, "role:alpha", 0).await);
    let edit = with_args(
        update_args("role:alpha#f1"),
        json!({"clear_fields": ["holder "]}),
    );
    assert!(turned_back("update_fact", edit, "role:alpha", 1).await);
}

#[tokio::test]
async fn a_padded_key_in_both_bags_is_one_key_in_both() {
    let sent = with_args(
        capture_args("person:alpha", "a claim"),
        json!({"fields": {"mood": "glad"},"sets": {"mood ": "sad"}}),
    );
    assert!(turned_back("capture", sent, "person:alpha", 0).await);
}
