//! A failed page read is named separately from readable pages left out (rule 130).

use crate::Jojobot;
use crate::harness::{TEST_SID, json_of};
use crate::memory::recall::RecallArgs;
use crate::memory::testing::{Down, add_args, healthy_and_down};
use jojobot_domain::memory::{EntityId, MemoryError};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

async fn recall_documents(jojobot: &Jojobot) -> Value {
    let args: RecallArgs = serde_json::from_value(json!({
        "kind": "person", "facts": false, "sid": TEST_SID,
    }))
    .expect("recall args");
    json_of(&jojobot.recall(Parameters(args)).await.expect("recall ok"))
}

/// Sabotage: treat a failed has_prose read as an empty page in recall.
#[tokio::test]
async fn a_page_whose_prose_cannot_be_asked_about_is_named_not_counted_as_none() {
    let (healthy, second) = healthy_and_down(Down::Nothing);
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
    let down = Arc::new(AtomicBool::new(true));
    let failed = down.clone();
    let reads = healthy
        .reads
        .clone()
        .with_subject_fault(move |read, subject| {
            if read == "has_prose" && subject == "person:lisa" && failed.load(Ordering::SeqCst) {
                Err(MemoryError::Store("the page cannot be read".into()))
            } else {
                Ok(())
            }
        });
    let jojobot = second.with_reads(reads);
    let body = recall_documents(&jojobot).await;
    assert_eq!(body["prose_left_out"]["count"], 1, "{body}");
    assert_eq!(
        body["prose_unread"]["handles"],
        json!(["person:lisa"]),
        "{body}"
    );
    for object in body["objects"].as_array().expect("objects") {
        assert!(object.get("_prose_unread").is_none(), "{object}");
    }
    down.store(false, Ordering::SeqCst);
    let healed = recall_documents(&jojobot).await;
    assert_eq!(healed["prose_left_out"]["count"], 2, "{healed}");
    assert!(healed.get("prose_unread").is_none(), "{healed}");
}
