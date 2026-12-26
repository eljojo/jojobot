//! **Contract: what `capture`, `update_fact` and `retract` refuse, and that a
//! refused call writes nothing.**

use serde_json::{Value, json};

use super::dsl::{Session, Story};
use super::lists::{a_list_on_the_trip, add_entry, read_back};

/// The thing's claims and every write of one claim, as one value to compare.
async fn stands(s: &Session, subject: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": subject, "facts": true, "details": true, "reship": true}),
    )
    .await
    .json()["objects"][0]["facts"]
        .clone()
}

#[tokio::test]
async fn retract_refuses_and_writes_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:alpha", "Alpha").await;
    let claim = s.fact("thing:alpha", "is here").await;
    let archived = s.fact("thing:alpha", "was there").await;
    s.call(
        "update_fact",
        json!({"address": archived, "status": "archived", "details": "moved"}),
    )
    .await;
    let before = stands(&s, "thing:alpha").await;

    let unknown = s
        .refused("retract", json!({"address": "thing:alpha#f99"}))
        .await;
    unknown.says(&claim);
    s.refused("retract", json!({"address": "thing:omega#f1"}))
        .await
        .says("thing:omega");
    s.refused("retract", json!({"address": archived}))
        .await
        .says("AlreadyRetracted");
    s.refused(
        "retract",
        json!({"address": claim, "reason": "@person:omega said so"}),
    )
    .await
    .says("person:omega");
    s.refused(
        "retract",
        json!({"address": claim, "reason": "one line\nand another"}),
    )
    .await;

    assert_eq!(stands(&s, "thing:alpha").await, before);
}

#[tokio::test]
async fn update_fact_refuses_and_writes_nothing() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:beta", "Beta").await;
    s.add("person:homer-simpson", "Homer Simpson").await;
    let claim = s.fact("thing:beta", "is here").await;
    let before = stands(&s, "thing:beta").await;

    for half in [
        json!({"shape": "about"}),
        json!({"object": "person:homer-simpson"}),
        json!({"keep": true, "content": "is elsewhere"}),
        json!({"keep": false}),
        json!({"stands_for": []}),
        json!({"stands_for": [claim]}),
        json!({"find": "here", "replace": "there", "field": "title"}),
        json!({"sets_add": {"tags": "a"}, "after": "first"}),
    ] {
        let mut args = json!({"address": claim});
        for (key, value) in half.as_object().expect("an object") {
            args[key] = value.clone();
        }
        s.refused("update_fact", args).await;
        assert_eq!(stands(&s, "thing:beta").await, before, "{half}");
    }

    let near = s
        .refused(
            "update_fact",
            json!({"address": claim, "shape": "about", "object": "person:homer"}),
        )
        .await;
    assert_eq!(
        near.json()["candidates"][0]["handle"],
        "person:homer-simpson",
        "{}",
        near.raw()
    );
    assert_eq!(stands(&s, "thing:beta").await, before);
}

#[tokio::test]
async fn capture_refuses_a_batch_whole_and_a_misplaced_argument() {
    let (_story, s) = Story::begin_with_session("bot:gamma").await;
    a_list_on_the_trip(&s, "packing", json!({"tick": "sink"})).await;
    let tent = add_entry(&s, "list:packing", "tent", None).await;
    let tick = json!({"entry": tent, "act": "done"});

    for mix in [
        json!({"entries": ["a"], "ticks": [tick]}),
        json!({"entries": ["a"], "content": "b"}),
        json!({"entries": ["a"], "tick": tick}),
        json!({"ticks": [tick], "after": "first"}),
        json!({"entries": []}),
        json!({"entries": ["a", {"content": "b", "shape": "about", "object": "thing:omega"}]}),
        json!({"content": "a", "drop": "bot:gamma#f1"}),
    ] {
        let mut args = json!({"subject": "list:packing", "provenance": "testimony"});
        for (key, value) in mix.as_object().expect("an object") {
            args[key] = value.clone();
        }
        let refused = s.refused("capture", args).await;
        assert_eq!(refused.json()["wrote"], false, "{mix}: {}", refused.raw());
        assert_eq!(read_back(&s, "list:packing").await, ["tent"], "{mix}");
    }

    let stray = s
        .refused(
            "capture",
            json!({"subject": "list:packing", "content": "stove", "provenance": "testimony",
                   "after": "list:packing#f99"}),
        )
        .await;
    stray.says(&tent);
    assert_eq!(read_back(&s, "list:packing").await, ["tent"]);
}
