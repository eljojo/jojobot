//! "What is it that changed?"
//!
//! The news about a thing a session holds names the kind of change. A change
//! under the thing that is not a write on it is no news.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn news(otto: &Session) -> Value {
    otto.call("recall", json!({"subject": "person:lisa"}))
        .await
        .json()["held_changed"]
        .clone()
}

#[tokio::test]
async fn the_news_of_a_held_thing_names_what_kind_of_change_it_was() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:lisa", "Lisa").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("thing:alpha", "Alpha").await;
    let other = story.as_bot("bot:assistant").await;
    for handle in ["thing:alpha", "bot:gamma"] {
        otto.call("recall", json!({"subject": handle})).await;
    }

    // Something filed under the thing is not a write on it.
    other.add_under("thing:alpha", "thing:beta", "Beta").await;
    assert_eq!(news(&otto).await, Value::Null);

    other
        .call(
            "update_entity",
            json!({"handle": "thing:alpha", "aliases": ["Kettle"]}),
        )
        .await;
    let renamed = news(&otto).await;
    assert_eq!(renamed[0]["handle"], "thing:alpha", "{renamed}");
    assert_eq!(renamed[0]["aliases"], true, "{renamed}");

    other
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "broken"}),
        )
        .await;
    let archived = news(&otto).await;
    assert_eq!(archived[0]["archived"], true, "{archived}");
    other
        .call(
            "archive_entity",
            json!({"handle": "thing:alpha", "reason": "mended", "restore": true}),
        )
        .await;
    let restored = news(&otto).await;
    assert_eq!(restored[0]["restored"], true, "{restored}");

    other
        .call(
            "set_charter",
            json!({"bot": "bot:gamma", "prose": "Counts the crates."}),
        )
        .await;
    let page = news(&otto).await;
    assert_eq!(page[0]["handle"], "bot:gamma", "{page}");
    assert_eq!(page[0]["page"], true, "{page}");

    other
        .call(
            "capture",
            json!({"subject": "thing:alpha", "content": "repotted",
                   "provenance": "testimony", "sets": {"pot": "clay"}}),
        )
        .await;
    let written = news(&otto).await;
    assert_eq!(written[0]["fields"], json!(["pot"]), "{written}");
}

#[tokio::test]
async fn a_claim_held_by_its_address_is_told_when_it_is_taken_back() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:lisa", "Lisa").await;
    otto.add("thing:alpha", "Alpha").await;
    let claim = otto.fact("thing:alpha", "the pot is clay").await;
    let other = story.as_bot("bot:assistant").await;
    otto.call("recall", json!({"records": [claim]})).await;

    other.retract(&claim, "it was another pot").await;

    let told = news(&otto).await;
    assert!(
        told.as_array().is_some_and(|all| all
            .iter()
            .any(|one| one == &json!({"address": claim, "claim": "archived"}))),
        "{told}"
    );
}
