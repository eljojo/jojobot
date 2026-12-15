//! "Where does a thing go when I do not say?"
//!
//! A bot that creates something without a parent finds it under itself, is told
//! so in the receipt with the call that moves it. The placement is read back
//! with `recall`, never from the receipt.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

fn thing(handle: &str, name: &str) -> Value {
    json!({"kind": "thing", "handle": handle, "name": name, "source": "user-named"})
}

/// The parent a `recall` of the handle reports, or none for a root. The object is
/// found first, so a missing key is not an empty answer.
async fn parent_of(s: &Session, handle: &str) -> Option<String> {
    let recalled = s.recall(handle).await;
    let object = &recalled.json()["objects"][0];
    assert_eq!(object["id"], handle, "{}", recalled.raw());
    object["parent"].as_str().map(str::to_string)
}

#[tokio::test]
async fn a_bots_parentless_create_lands_under_the_bot_and_the_receipt_says_so() {
    let (_story, s) = Story::begin_with_session("bot:marge").await;

    // The plain path.
    let made = s.call("add_entity", thing("delta", "Delta")).await;
    assert_eq!(
        parent_of(&s, "thing:delta").await.as_deref(),
        Some("bot:marge")
    );

    assert_eq!(
        made.json()["derived"]["parent"],
        "bot:marge",
        "{}",
        made.raw()
    );
    s.add("thing:kettle", "Kettle").await;
    s.call(
        "rename_entity",
        json!({"handle":"thing:delta", "to":"thing:delta", "parent":"thing:kettle"}),
    )
    .await;
    assert_eq!(
        parent_of(&s, "thing:delta").await.as_deref(),
        Some("thing:kettle")
    );
}
