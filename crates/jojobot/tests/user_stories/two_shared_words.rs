//! Two names that share two rare words are probably one part of the world.
//!
//! `Springfield Nuclear Plant` and `Nuclear Plant Tours` are neither a typo
//! apart nor one inside the other, so the older screens let the second through
//! and the bot made a duplicate. The new reason refuses it with the existing
//! thing named, lifted with the token and a reason. One shared word is a family
//! name or a category and is not evidence, and a stop word is never a shared
//! word.

use super::dsl::Story;
use serde_json::json;

fn creation(kind: &str, handle: &str, name: &str) -> serde_json::Value {
    json!({"kind": kind, "handle": handle, "name": name, "source": "user-named"})
}

/// The handles of every thing of `kind`, as a listing names them.
async fn handles_of_kind(s: &super::dsl::Session, kind: &str) -> Vec<String> {
    let listed = s
        .shape(&format!("every {kind}"), json!({ "kind": kind }))
        .await;
    listed.json()["objects"]
        .as_array()
        .unwrap_or_else(|| panic!("a recall answers with objects: {}", listed.raw()))
        .iter()
        .filter_map(|o| o["id"].as_str().map(str::to_string))
        .collect()
}

fn with(mut call: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    let (call, extra) = (call.as_object_mut().unwrap(), extra.as_object().unwrap());
    for (key, value) in extra {
        call.insert(key.clone(), value.clone());
    }
    serde_json::Value::Object(call.clone())
}

#[tokio::test]
async fn two_shared_words_are_refused_and_land_with_a_reason_and_the_reason_is_kept() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add(
        "place:springfield-nuclear-plant",
        "Springfield Nuclear Plant",
    )
    .await;

    let tours = creation(
        "place",
        "contract-nuclear-plant-tours",
        "Nuclear Plant Tours",
    );
    let refusal = s.refused("add_entity", tours.clone()).await;
    refusal
        .says("place:springfield-nuclear-plant")
        .says("shared-word");
    let token = refusal.advised("override_token");

    // The token alone is refused again, asking for the reason by name.
    s.refused(
        "add_entity",
        with(tours.clone(), json!({"override_token": &token})),
    )
    .await
    .says("override_reason")
    .says("place:springfield-nuclear-plant");
    // Nothing was made: the handle names nothing, and no place holds it. The
    // plant is in the same listing, so the listing is the one that would show it.
    s.refused(
        "recall",
        json!({"subject": "place:contract-nuclear-plant-tours"}),
    )
    .await;
    let places = handles_of_kind(&s, "place").await;
    assert!(
        places
            .iter()
            .any(|h| h == "place:springfield-nuclear-plant"),
        "{places:?}"
    );
    assert!(
        !places
            .iter()
            .any(|h| h == "place:contract-nuclear-plant-tours"),
        "{places:?}"
    );

    s.call(
        "add_entity",
        with(
            tours,
            json!({
                "override_token": &token,
                "override_reason": "a company that sells tours of the plant, not the plant",
            }),
        ),
    )
    .await
    .says("place:contract-nuclear-plant-tours");
    assert!(
        handles_of_kind(&s, "place")
            .await
            .iter()
            .any(|h| h == "place:contract-nuclear-plant-tours"),
        "the place landed with the reason"
    );
    s.recall("place:contract-nuclear-plant-tours")
        .await
        .says("told_apart_by")
        .says("company");

    s.wrap("made the tour company beside the plant, with the why")
        .await;
}
