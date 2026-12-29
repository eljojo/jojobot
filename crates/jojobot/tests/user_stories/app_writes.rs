//! "Let the line watcher file its own records, and show me which ones are its."
//!
//! An app makes a thing under its grant. The claim that comes with it says which
//! app wrote it, and no bot writes over it. The app sends the arguments its
//! operation lists and writes the kinds its grant names.

use jojobot_domain::app::operations::OperationSpec;
use serde_json::{Value, json};

use super::dsl::{Session, Story};

const APP: &str = "springfield-maker";

/// An app that creates and writes roles under one key.
fn grants() -> Vec<OperationSpec> {
    ["add_entity", "capture"]
        .map(|operation| {
            serde_json::from_value(json!({
                "operation": operation, "kinds": ["role"], "keys": ["watch_state"]
            }))
            .expect("a grant the server can hold")
        })
        .into()
}

fn creation(handle: &str, name: &str) -> Value {
    json!({"kind": "role", "handle": handle, "name": name, "source": "the maker",
           "sets": {"watch_state": "ok"}})
}

/// **The thing as a read serves it**, with its claims.
async fn thing(s: &Session, handle: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": handle, "facts": true, "details": true, "reship": true}),
    )
    .await
    .json()["objects"][0]
        .clone()
}

#[tokio::test]
async fn a_thing_an_app_made_is_read_and_edited_and_its_claim_keeps_the_apps_mark() {
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, grants()).await;
    let s = story.session().await;

    let (status, made) = story
        .app_calls(&token, "add_entity", creation("delta", "Delta"))
        .await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["handle"], "role:delta", "{made}");
    let claim = made["first_claim"]
        .as_str()
        .expect("the creation names its claim")
        .to_string();

    let held = thing(&s, "role:delta").await;
    assert_eq!(held["name"], "Delta", "{held}");
    assert_eq!(held["source"], "the maker", "{held}");
    assert_eq!(held["fields"]["watch_state"], "ok", "{held}");
    let first = &held["facts"][0];
    assert_eq!(first["address"], claim.as_str(), "{held}");
    assert_eq!(first["recorded_by"]["app"], APP, "{held}");
    assert_eq!(first["recorded_by"]["grant"], "add_entity", "{held}");
    assert!(first["recorded_by"]["received_at"].is_string(), "{held}");

    // A bot does not write over the app's claim.
    let refusal = s
        .refused(
            "update_fact",
            json!({"address": claim, "content": "Delta is mine."}),
        )
        .await;
    assert_eq!(
        refusal.json()["refusal_code"],
        "AppClaimRewritten",
        "{}",
        refusal.raw()
    );
    assert_eq!(thing(&s, "role:delta").await["facts"], held["facts"]);

    // The thing is no one app's: a bot edits it, and the claim keeps its mark.
    s.call(
        "update_entity",
        json!({"handle": "role:delta", "name": "Delta at the gate"}),
    )
    .await;
    s.wrap("renamed the role the maker filed").await;
    let restarted = story.restarted().await;
    let after = thing(&restarted.session().await, "role:delta").await;
    assert_eq!(after["name"], "Delta at the gate", "{after}");
    assert_eq!(after["facts"][0]["recorded_by"]["app"], APP, "{after}");
}

/// **An argument the operation does not list refuses the call**, naming the
/// argument, and nothing of the call is written. An argument sent as null is
/// not sent.
#[tokio::test]
async fn an_app_sends_the_arguments_its_operation_lists_and_no_other() {
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, grants()).await;
    let s = story.session().await;
    let (status, made) = story
        .app_calls(&token, "add_entity", creation("delta", "Delta"))
        .await;
    assert_eq!(status, 200, "{made}");
    let before = thing(&s, "role:delta").await;

    for (argument, value) in [
        ("provenance", json!("testimony")),
        ("standing", json!("settled")),
        ("fields", json!({"starred": "true"})),
        ("refs", json!(["role:delta"])),
        ("derived_from", json!("role:delta#f1")),
        ("object", json!("role:delta")),
        ("override_token", json!("beta")),
        ("request_id", json!("beta")),
        ("sid", json!("beta")),
    ] {
        let mut body = json!({"subject": "role:delta", "content": "Seen at the gate."});
        body[argument] = value;
        let (status, refused) = story.app_calls(&token, "capture", body).await;
        assert_eq!(status, 403, "{argument}: {refused}");
        let why = refused["error"].as_str().unwrap_or_default();
        assert!(why.contains(argument), "{argument}: {refused}");
        assert_eq!(thing(&s, "role:delta").await, before, "{argument}");
    }

    for (argument, value) in [
        ("parent", json!("role:delta")),
        ("root", json!(true)),
        ("aliases", json!(["the gatekeeper"])),
        ("crm", json!("card-12")),
        ("boot", json!("always")),
        ("override_reason", json!("another one")),
    ] {
        let mut body = creation("epsilon", "Epsilon");
        body[argument] = value;
        let (status, refused) = story.app_calls(&token, "add_entity", body).await;
        assert_eq!(status, 403, "{argument}: {refused}");
        let why = refused["error"].as_str().unwrap_or_default();
        assert!(why.contains(argument), "{argument}: {refused}");
        s.refused("recall", json!({"subject": "role:epsilon"}))
            .await;
    }

    let mut body = creation("epsilon", "Epsilon");
    body["parent"] = Value::Null;
    let (status, made) = story.app_calls(&token, "add_entity", body).await;
    assert_eq!(status, 200, "{made}");
}

/// **A grant names the kinds an app makes.** A kind outside it, a bot among
/// them, is refused naming the kind, and nothing is made.
#[tokio::test]
async fn an_app_makes_only_the_kinds_its_grant_names() {
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, grants()).await;
    let s = story.session().await;

    for (kind, handle) in [("thing", "thing:handcart"), ("bot", "bot:bart")] {
        let mut body = creation(handle.split_once(':').expect("kind:slug").1, "Handcart");
        body["kind"] = json!(kind);
        let (status, refused) = story.app_calls(&token, "add_entity", body).await;
        assert_eq!(status, 403, "{kind}: {refused}");
        let why = refused["error"].as_str().unwrap_or_default();
        assert!(why.contains(&format!("the kind {kind} ")), "{refused}");
        s.refused("recall", json!({"subject": handle})).await;
    }

    // A claim on a bot is outside every grant.
    let before = thing(&s, "bot:marge").await;
    let (status, refused) = story
        .app_calls(
            &token,
            "capture",
            json!({"subject": "bot:marge", "content": "Seen at the gate."}),
        )
        .await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(thing(&s, "bot:marge").await, before);
}

/// **No call of a connected app moves the settings record.** An app has no verb that renames,
/// merges or archives, and a creation under its handle makes nothing.
#[tokio::test]
async fn an_app_has_no_call_that_moves_the_settings_record() {
    let grant = serde_json::from_value(json!({
        "operation": "add_entity", "kinds": ["topic"], "keys": []
    }))
    .expect("a grant the server can hold");
    let (story, token) = Story::begin_serving_an_app("bot:marge", APP, vec![grant]).await;
    let s = story.session().await;
    let before = thing(&s, "topic:instance").await;

    for (operation, body) in [
        (
            "rename_entity",
            json!({"handle": "topic:instance", "to": "topic:kappa"}),
        ),
        (
            "merge_entities",
            json!({"duplicate": "topic:instance", "survivor": "topic:theta"}),
        ),
        (
            "archive_entity",
            json!({"handle": "topic:instance", "reason": "a mistaken write"}),
        ),
    ] {
        let (status, said) = story.app_calls(&token, operation, body).await;
        assert_ne!(status, 200, "{operation}: {said}");
    }
    let (status, said) = story
        .app_calls(
            &token,
            "add_entity",
            json!({"kind": "topic", "handle": "instance", "name": "Kappa", "source": "the maker"}),
        )
        .await;
    assert_ne!(status, 200, "{said}");
    assert_eq!(thing(&s, "topic:instance").await, before);
}
