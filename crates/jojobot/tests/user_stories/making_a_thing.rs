//! "Make a note of this new thing."
//!
//! What a creation answers, what a later read shows after a restart, and that
//! a creation that is refused leaves nothing in the log.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// A creation of a thing at the root, with `extra` arguments over it.
fn making(kind: &str, slug: &str, name: &str, extra: Value) -> Value {
    let mut args = json!({
        "kind": kind, "handle": slug, "name": name, "source": "user-named",
    });
    for (key, value) in extra.as_object().expect("extra arguments are an object") {
        args[key] = value.clone();
    }
    args
}

/// The same world served again, so what it reads was read back from the log,
/// and a session on it. The server stops when the story it returns is dropped.
async fn after_a_restart(story: &Story) -> (Story, Session) {
    let again = story.restarted().await;
    let session = again.session_in("America/Toronto", Some("new")).await;
    (again, session)
}

/// The one object a recall of `handle` serves.
async fn served(who: &Session, handle: &str) -> Value {
    who.recall(handle).await.json()["objects"][0].clone()
}

/// **A refused creation answers blocked and adds nothing to the log.**
async fn refused_writing_nothing(story: &Story, who: &Session, sent: Value) -> Value {
    let before = story.log_events().await;
    let refusal = who.refused("add_entity", sent.clone()).await.json();
    assert_eq!(story.log_events().await, before, "{sent}: {refusal}");
    refusal
}

/// **A thing made with no parent sits under the bot that made it**, the receipt
/// names that bot, and a rename that names another parent moves it. A creation
/// that asks for the root sits under nothing.
#[tokio::test]
async fn a_thing_made_with_no_parent_sits_under_its_maker() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    let made = s
        .call("add_entity", making("thing", "gamma", "Gamma", json!({})))
        .await
        .json();
    assert_eq!(made["derived"]["parent"], "bot:otto", "{made}");

    let at_the_root = s
        .call(
            "add_entity",
            making("thing", "theta", "Theta", json!({"root": true})),
        )
        .await
        .json();
    assert!(at_the_root["derived"]["parent"].is_null(), "{at_the_root}");

    let (_again, later) = after_a_restart(&story).await;
    assert_eq!(served(&later, "thing:gamma").await["parent"], "bot:otto");
    assert_eq!(served(&later, "thing:theta").await.get("parent"), None);

    let arguments = json!({"handle": "thing:gamma", "to": "thing:gamma", "parent": "topic:zeta"});
    later.call("rename_entity", arguments).await;
    assert_eq!(served(&later, "thing:gamma").await["parent"], "topic:zeta");
}

/// **What a creation says about a thing is what a read serves after a
/// restart**: its name, aliases, source, task card, boot mark, parent and the
/// keys it set.
#[tokio::test]
async fn what_a_creation_says_is_served_after_a_restart() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    s.call(
        "add_entity",
        making(
            "thing",
            "gamma",
            "Gamma",
            json!({
                "aliases": ["Kappa", "Lambda"], "crm": "card-4711", "boot": "always",
                "parent": "topic:zeta", "sets": {"shade": "green"},
            }),
        ),
    )
    .await;

    let (_again, later) = after_a_restart(&story).await;
    let gamma = served(&later, "thing:gamma").await;
    assert_eq!(gamma["name"], "Gamma", "{gamma}");
    assert_eq!(
        gamma["alternateName"],
        json!(["Kappa", "Lambda"]),
        "{gamma}"
    );
    assert_eq!(gamma["source"], "user-named", "{gamma}");
    assert_eq!(gamma["crm"], "card-4711", "{gamma}");
    assert_eq!(gamma["boot"], "always", "{gamma}");
    assert_eq!(gamma["parent"], "topic:zeta", "{gamma}");
    assert_eq!(gamma["fields"]["shade"], "green", "{gamma}");
    later.find("Lambda").await.says("thing:gamma");
}

/// **A loop or a promise that names no parent is refused and is not placed
/// under its maker.** Each lands once it names one.
#[tokio::test]
async fn a_loop_or_a_promise_with_no_parent_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    let loops = [("rhythm", "sigma", "Sigma"), ("promise", "kappa", "Kappa")];
    for (kind, slug, name) in loops {
        refused_writing_nothing(&story, &s, making(kind, slug, name, json!({}))).await;
        s.list(kind).await.never_says(&format!("{kind}:{slug}"));
    }
    for (kind, slug, name) in loops {
        s.call(
            "add_entity",
            making(kind, slug, name, json!({"parent": "topic:zeta"})),
        )
        .await
        .says(&format!("{kind}:{slug}"));
    }
}

/// **A creation that asks for the root and names a parent is refused**, and so
/// is one that names a parent nobody holds. The second lands once the parent
/// is there.
#[tokio::test]
async fn a_creation_that_cannot_be_placed_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    let both = making(
        "thing",
        "gamma",
        "Gamma",
        json!({"root": true, "parent": "topic:zeta"}),
    );
    refused_writing_nothing(&story, &s, both).await;

    let under_nobody = making("thing", "gamma", "Gamma", json!({"parent": "topic:omega"}));
    let refusal = refused_writing_nothing(&story, &s, under_nobody.clone()).await;
    assert_eq!(refusal["attempted"], "topic:omega", "{refusal}");
    s.list("thing").await.never_says("thing:gamma");

    s.add("topic:omega", "Omega").await;
    s.call("add_entity", under_nobody).await.says("thing:gamma");
}

/// **A value the server cannot take is refused before anything is written**:
/// an unknown kind, an unknown boot mark, a blank name and a blank source.
#[tokio::test]
async fn a_creation_with_a_value_nobody_can_read_writes_nothing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    for sent in [
        making("gadget", "gamma", "Gamma", json!({})),
        making("thing", "gamma", "Gamma", json!({"boot": "sometimes"})),
        making("thing", "gamma", "   ", json!({})),
        making("thing", "gamma", "Gamma", json!({"source": "   "})),
    ] {
        refused_writing_nothing(&story, &s, sent).await;
    }
    s.list("thing").await.never_says("thing:gamma");
}

/// **A handle that is taken stays with its owner**: no override token or
/// reason makes a second thing under it.
#[tokio::test]
async fn a_taken_handle_is_refused_with_and_without_an_override() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:gamma", "Gamma").await;

    let again = making("thing", "gamma", "Kappa", json!({"root": true}));
    let first = refused_writing_nothing(&story, &s, again.clone()).await;

    // The refusal hands out no token, so the one sent is made up.
    let advice = first["how_to_proceed"].as_str().expect("advice");
    assert!(!advice.contains("override_token: \""), "{first}");
    let mut forced = again;
    forced["override_token"] = json!("0000000000000000");
    forced["override_reason"] = json!("a second lamp");
    refused_writing_nothing(&story, &s, forced).await;

    let (_again, later) = after_a_restart(&story).await;
    assert_eq!(served(&later, "thing:gamma").await["name"], "Gamma");
}

/// **A bot that is refused leaves no bot and no box**, whether its aliases or a
/// key it sets is the part that cannot be taken. Mail to it is refused, and the
/// corrected creation lands with its box.
#[tokio::test]
async fn a_refused_bot_leaves_no_bot_and_no_box() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:zeta", "Zeta").await;

    for extra in [
        json!({"aliases": ["x".repeat(28_000)]}),
        json!({"sets": {"reports_to": "bot:sigma"}}),
    ] {
        let sent = making("bot", "gamma", "Gamma", extra);
        refused_writing_nothing(&story, &s, sent).await;
        s.refused(
            "post_message",
            json!({"to": "bot:gamma", "body": "the lamp"}),
        )
        .await;
    }

    let made = s
        .call("add_entity", making("bot", "gamma", "Gamma", json!({})))
        .await
        .json();
    assert_eq!(made["mailbox"], "gamma", "{made}");
    let (_again, later) = after_a_restart(&story).await;
    later
        .call(
            "post_message",
            json!({"to": "bot:gamma", "body": "the lamp"}),
        )
        .await;
}
