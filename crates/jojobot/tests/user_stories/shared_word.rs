//! "I searched for a place, found nothing, and made it. Was it already there?"
//!
//! **A search that finds nothing names the things that share a word with it.**
//! A caller who searched for a wharf road and got an empty answer created a
//! place three lines later, beside a wharf the store already held under another
//! name. The empty answer says what shares a word with the query, so the next
//! step is a question and not a guess. It only says: it never refuses, and an
//! answer with hits carries no such note.

use serde_json::json;

use super::dsl::{Answer, Story};

/// **What an empty search names**, read from the field it lives in: each thing
/// it says shares a word with the query, and the words shared. Empty when the
/// answer carries no note, which is not the same as a note naming nobody.
fn named(answer: &Answer) -> Vec<(String, Vec<String>)> {
    answer.json()["shares_a_word"]["things"]
        .as_array()
        .map(|things| {
            things
                .iter()
                .map(|thing| {
                    let shared = thing["shares"]
                        .as_array()
                        .map(|words| {
                            words
                                .iter()
                                .filter_map(|word| word.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    (thing["id"].as_str().unwrap_or_default().to_string(), shared)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the answer carries a `shares_a_word` note at all.
fn carries_the_note(answer: &Answer) -> bool {
    answer.json().get("shares_a_word").is_some()
}

#[tokio::test]
async fn an_empty_search_names_the_place_that_shares_a_word_with_it() {
    let (story, writer) = Story::begin_with_session("bot:otto").await;
    writer.add("place:wonder-wharf", "Wonder Wharf").await;
    writer.add("person:lisa", "Lisa").await;
    writer.add("bot:sigma", "Sigma").await;
    let reader = story.as_bot("bot:sigma").await;

    // ── nothing matches the query, and one place shares a word with it ───────
    let empty = reader
        .call("search", json!({"query": "commute bridge wharf road"}))
        .await;
    empty.number("/count", 0);
    assert_eq!(
        named(&empty),
        [("place:wonder-wharf".to_string(), vec!["wharf".to_string()])],
        "{}",
        empty.raw()
    );

    // ── a hit carries no such note ───────────────────────────────────────────
    let hit = reader.call("search", json!({"query": "wonder"})).await;
    hit.says("place:wonder-wharf");
    assert!(!carries_the_note(&hit), "{}", hit.raw());

    // ── an empty answer with no shared word names nothing ────────────────────
    let none = reader
        .call("search", json!({"query": "zzzqx nomatchatall"}))
        .await;
    none.number("/count", 0);
    assert!(!carries_the_note(&none), "{}", none.raw());

    // ── a kind that was asked for narrows what is named ──────────────────────
    let other_kind = reader
        .call(
            "search",
            json!({"query": "commute bridge wharf road", "kind": "person"}),
        )
        .await;
    other_kind.number("/count", 0);
    assert!(named(&other_kind).is_empty(), "{}", other_kind.raw());
}
