//! "Is there really nothing, or did you skip something? And if I ask twice, is
//! the second answer news?"
//!
//! An empty box names the replaced mail it did not list, and a repeated write
//! answers with what it saved, leaving later news for the next call.

use serde_json::{Value, json};

use super::dsl::Story;

#[tokio::test]
async fn an_empty_delivery_counts_the_replaced_mail_it_passed_over() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let first = s
        .post("gamma", "the shipment", "the shipment lands Monday")
        .await;
    s.call(
        "post_message",
        json!({"to": "gamma", "body": "the shipment lands Friday", "supersedes": first}),
    )
    .await;
    let gamma = story.as_bot("bot:gamma").await;
    let taken = gamma.drain().await.json();
    let id = taken["messages"][0]["id"].as_str().expect("an id");
    gamma.processed(id, "noted").await;

    let empty = gamma.drain().await.json();

    let searched = empty["searched"].as_str().unwrap_or_default();
    assert!(searched.contains("superseded mail (1)"), "{empty}");
    assert!(searched.contains("processed mail (1)"), "{empty}");
}

#[tokio::test]
async fn a_repeated_write_samples_no_news_and_the_next_call_still_owes_it() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:homer", "Homer").await;
    s.add("person:lisa", "Lisa").await;
    s.fact("person:homer", "likes donuts").await;
    s.call("recall", json!({"subject": "person:homer", "facts": true}))
        .await;
    let write = json!({"subject": "person:lisa", "content": "plays the clarinet",
                       "request_id": "lisa-clarinet"});
    let first = s.call("capture", write.clone()).await.json();
    assert!(first.get("held_changed").is_none(), "{first}");
    let other = story.as_bot("bot:assistant").await;
    other.fact("person:homer", "likes beer").await;

    let repeat = s.call("capture", write).await.json();
    let next: Value = s
        .call("recall", json!({"subject": "person:lisa"}))
        .await
        .json();

    assert_eq!(repeat["repeat"], true, "{repeat}");
    assert!(repeat.get("held_changed").is_none(), "{repeat}");
    assert_eq!(next["held_changed"][0]["handle"], "person:homer", "{next}");
}
