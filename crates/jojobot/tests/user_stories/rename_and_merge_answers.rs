//! "I renamed a thing, or folded two into one. What did jojobot tell me, and
//! what does a later read show?"
//!
//! A story's restart serves the same State again: it does not replay a log.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn read(s: &Session, subject: &str) -> Value {
    s.call(
        "recall",
        json!({"subject": subject, "facts": true, "reship": true}),
    )
    .await
    .json()
}

fn claims(read: &Value) -> Vec<String> {
    read["objects"][0]["facts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|fact| fact["content"].as_str().map(str::to_string))
        .collect()
}

/// **A rename answers with the new handle, says when the display name stayed,
/// and moves the thing under the parent it names.** A bot's rename also names
/// its box. The claims read under the new handle, before and after a restart.
#[tokio::test]
async fn a_rename_says_what_moved_and_a_later_read_shows_it() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:delta", "Epsilon").await;
    s.add("topic:widgets", "Widgets").await;
    s.add("bot:theta", "Theta").await;
    s.fact("thing:gamma", "holds the spare fuses").await;

    let moved = s
        .call(
            "rename_entity",
            json!({"handle": "thing:gamma", "to": "thing:kettle", "parent": "topic:widgets"}),
        )
        .await
        .json();
    assert_eq!(moved["id"], "thing:kettle", "{moved}");
    assert_eq!(moved["parent"], "topic:widgets", "{moved}");
    let note = moved["name_note"].as_str().unwrap_or_default();
    assert!(note.contains("Gamma"), "{moved}");
    assert!(moved["mailbox"].is_null(), "{moved}");

    let matching = s
        .call(
            "rename_entity",
            json!({"handle": "thing:delta", "to": "thing:epsilon"}),
        )
        .await
        .json();
    assert_eq!(matching["id"], "thing:epsilon", "{matching}");
    assert!(matching["name_note"].is_null(), "{matching}");

    let bot = s
        .call(
            "rename_entity",
            json!({"handle": "bot:theta", "to": "bot:omega"}),
        )
        .await
        .json();
    assert_eq!(bot["mailbox"], "omega", "{bot}");

    let again = story.restarted().await;
    let later = again.session_carried_from(&s).await;
    for reader in [&s, &later] {
        let now = read(reader, "thing:kettle").await;
        assert_eq!(now["objects"][0]["id"], "thing:kettle", "{now}");
        assert_eq!(now["objects"][0]["parent"], "topic:widgets", "{now}");
        assert_eq!(claims(&now), ["holds the spare fuses"], "{now}");
    }
}

/// **A merge answers with what it folded, where it went and how many claims
/// moved.** A later read of the survivor holds both sides' claims, and a read
/// of the folded thing names the survivor, before and after a restart.
#[tokio::test]
async fn a_merge_says_what_moved_and_a_later_read_shows_it() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:theta", "Theta").await;
    s.add("thing:kettle", "Kettle").await;
    s.add("thing:epsilon", "Epsilon").await;
    s.fact("thing:gamma", "holds the spare fuses").await;
    s.fact("thing:gamma", "sits by the door").await;
    s.fact("thing:theta", "was painted green").await;

    let folded = s
        .call(
            "merge_entities",
            json!({"duplicate": "thing:gamma", "survivor": "thing:theta",
                   "reason": "filed twice"}),
        )
        .await
        .json();
    assert_eq!(folded["merged"], "thing:gamma", "{folded}");
    assert_eq!(folded["now_resolves_to"], "thing:theta", "{folded}");
    assert_eq!(folded["survivor"]["id"], "thing:theta", "{folded}");
    assert_eq!(folded["claims_moved"], 2, "{folded}");
    assert_eq!(folded["addresses_changed"], true, "{folded}");
    let account = folded["record"]["content"].as_str().unwrap_or_default();
    assert!(account.contains("twice"), "{folded}");

    let empty = s
        .call(
            "merge_entities",
            json!({"duplicate": "thing:kettle", "survivor": "thing:epsilon"}),
        )
        .await
        .json();
    assert_eq!(empty["claims_moved"], 0, "{empty}");
    assert_eq!(empty["addresses_changed"], false, "{empty}");

    let again = story.restarted().await;
    let later = again.session_carried_from(&s).await;
    for reader in [&s, &later] {
        let now = read(reader, "thing:theta").await;
        let held = claims(&now);
        for claim in [
            "holds the spare fuses",
            "sits by the door",
            "was painted green",
        ] {
            assert!(held.iter().any(|c| c == claim), "{claim}: {now}");
        }
        let gone = read(reader, "thing:gamma").await;
        assert_eq!(gone["objects"][0]["merged_into"], "thing:theta", "{gone}");
    }
}

/// **A rename or a merge that is refused writes nothing**, and the refusal
/// names the handle it refused over.
#[tokio::test]
async fn a_refused_rename_or_merge_writes_nothing() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:theta", "Theta").await;
    s.add("thing:kettle", "Kettle").await;
    s.merge_entities("thing:gamma", "thing:theta", "filed twice", None)
        .await;

    let rename = |handle: &str, to: &str| ("rename_entity", json!({"handle": handle, "to": to}));
    let merge = |duplicate: &str, survivor: &str| {
        (
            "merge_entities",
            json!({"duplicate": duplicate, "survivor": survivor}),
        )
    };
    let under = |parent: &str| {
        (
            "rename_entity",
            json!({"handle": "thing:kettle", "to": "thing:kettle", "parent": parent}),
        )
    };
    let refused = [
        (rename("thing:gamma", "thing:epsilon"), "thing:gamma"),
        (merge("thing:gamma", "thing:kettle"), "thing:gamma"),
        (merge("thing:kettle", "thing:gamma"), "thing:gamma"),
        (merge("thing:omega", "thing:theta"), "thing:omega"),
        (merge("thing:theta", "thing:omega"), "thing:omega"),
        (rename("thing:omega", "thing:epsilon"), "thing:omega"),
        (rename("thing:kettle", "thing:theta"), "thing:theta"),
        (under("topic:omega"), "topic:omega"),
        (under("thing:kettle"), "thing:kettle"),
    ];
    for ((verb, args), names) in refused {
        let before = story.log_events().await;
        let answer = s.refused(verb, args.clone()).await;
        answer.says(names);
        assert_ne!(
            answer.json()["wrote"],
            true,
            "{verb} {args}: {}",
            answer.raw()
        );
        assert_eq!(before, story.log_events().await, "{verb} {args}");
    }
}
