//! "Did my write do what the answer says, and nothing I was not told?"
//!
//! The writes that came apart when they became one decision: a folded thing, a
//! review mark, several claims in one call, a run's first words.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn claims(s: &Session, subject: &str) -> Vec<String> {
    let args = json!({"subject": subject, "facts": true, "reship": true, "review_marks": true});
    let read = s.call("recall", args).await.json();
    let facts = read["objects"][0]["facts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    facts
        .iter()
        .filter_map(|fact| fact["content"].as_str().map(str::to_string))
        .collect()
}

/// **A thing folded into another is not written about**, and the answer names the survivor.
#[tokio::test]
async fn an_edit_of_a_folded_thing_names_the_survivor() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:red-kite", "The red kite").await;
    s.add("thing:blue-kite", "The blue kite").await;
    s.merge_entities("thing:red-kite", "thing:blue-kite", "one kite", None)
        .await;

    let sets = json!({"handle": "thing:red-kite", "sets": {"color": "red"}});
    s.refused("update_entity", sets)
        .await
        .says("thing:blue-kite");
    let defrag = story.as_bot("bot:defrag").await;
    let mark = json!({"handle": "thing:red-kite", "reviewed": true});
    defrag
        .refused("update_entity", mark)
        .await
        .says("thing:blue-kite");
}

/// **A review is a review with a key copied from a read beside it.**
#[tokio::test]
async fn a_review_sent_with_a_key_of_a_read_marks_the_thing() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:red-kite", "The red kite").await;
    let defrag = story.as_bot("bot:defrag").await;
    let copied = json!({"handle": "thing:red-kite", "reviewed": true, "sets": {"defragged_at": "2026-01-01T00:00:00Z"}});
    defrag.call("update_entity", copied).await;
    assert_eq!(
        claims(&defrag, "thing:red-kite").await,
        ["Reviewed @thing:red-kite."]
    );
    let waits = json!({"unreviewed": true, "kind": "thing", "reship": true});
    let waiting = defrag.call("recall", waits).await.json();
    assert_eq!(waiting["count"], 0, "{waiting}");
}

/// A new name given by the reviewer is said as a review, not as a list of no keys.
#[tokio::test]
async fn a_new_name_given_in_a_review_reads_as_a_review() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("thing:red-kite", "The red kite").await;
    let defrag = story.as_bot("bot:defrag").await;
    defrag
        .call(
            "update_entity",
            json!({"handle": "thing:red-kite", "name": "The scarlet kite"}),
        )
        .await;
    assert_eq!(
        claims(&defrag, "thing:red-kite").await,
        ["Reviewed @thing:red-kite."]
    );
}

/// **Several claims in one call are told what one claim is told**: what jojobot stored beside
/// them, and each warning at its item.
#[tokio::test]
async fn several_claims_are_told_what_one_claim_is_told() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("list:packing", "Packing").await;
    let source = s.fact("list:packing", "what the scout said").await;
    let gone = json!({"address": source, "status": "archived", "details": "the scout left"});
    s.call("update_fact", gone).await;
    let call = json!({"subject": "list:packing", "entries": ["the tent", "the lamp"],
        "provenance": "testimony", "derived_from": source});
    let told = s.call("capture", call).await.json();
    assert_eq!(told["derived"]["standing"], "settled", "{told}");
    let entries = told["entries"].as_array().expect("the entries");
    assert_eq!(entries.len(), 2, "{told}");
    for entry in entries {
        assert!(entry["warnings"].to_string().contains(&source), "{told}");
    }
}

/// **A run's first words are checked like its later ones**: the stored form of a link is
/// jojobot's own, in the focus as in the entry.
#[tokio::test]
async fn the_first_focus_of_a_run_is_checked_like_a_later_one() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let forged = json!({"entry": "mended the tarps", "focus": "see @#abcdefgh1234"});
    let first: Value = s.refused("journal", forged.clone()).await.json();
    s.journal("mended the tarps").await;
    let later: Value = s.refused("journal", forged).await.json();
    assert_eq!(first["how_to_proceed"], later["how_to_proceed"], "{first}");
}
