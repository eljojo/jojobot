//! Readable pages omitted from a recall are counted without an unreadable-page marker.

use crate::Jojobot;
use crate::harness::{TEST_SID, json_of};
use crate::memory::recall::RecallArgs;
use crate::memory::testing::{Down, add_args, healthy_and_down};
use jojobot_domain::memory::EntityId;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

async fn recall_documents(jojobot: &Jojobot) -> Value {
    let args: RecallArgs = serde_json::from_value(json!({
        "kind": "person", "facts": false, "sid": TEST_SID,
    }))
    .expect("recall args");
    json_of(&jojobot.recall(Parameters(args)).await.expect("recall ok"))
}

/// Both written pages are counted when prose is omitted; no unreadable-page mark escapes.
#[tokio::test]
async fn readable_pages_left_out_are_counted_without_an_unreadable_mark() {
    let (healthy, _) = healthy_and_down(Down::Nothing);
    for (handle, name) in [("homer", "Homer"), ("lisa", "Lisa")] {
        healthy
            .add_entity(Parameters(add_args("person", handle, name)))
            .await
            .expect("add_entity ok");
        healthy
            .writes
            .set_prose(
                &EntityId::person(format!("person:{handle}")),
                "A page with words on it.",
                None,
            )
            .await
            .expect("the page is set");
    }
    let body = recall_documents(&healthy).await;
    assert_eq!(body["prose_left_out"]["count"], 2, "{body}");
    assert!(body.get("prose_unread").is_none(), "{body}");
    for object in body["objects"].as_array().expect("objects") {
        assert!(object.get("_prose_unread").is_none(), "{object}");
    }
}
