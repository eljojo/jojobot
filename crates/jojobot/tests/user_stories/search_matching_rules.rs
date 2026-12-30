//! "I half remember what I wrote. Which of my words does the search need?"

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn hits(s: &Session, asked: Value) -> Vec<Value> {
    s.call("search", asked).await.json()["results"]
        .as_array()
        .expect("a search answers with results")
        .clone()
}

/// The addresses of the claims that are hits, sorted.
async fn claims(s: &Session, asked: Value) -> Vec<String> {
    let mut found: Vec<String> = hits(s, asked)
        .await
        .iter()
        .filter(|hit| hit["hit"] == "fact")
        .map(|hit| hit["address"].as_str().expect("an address").to_string())
        .collect();
    found.sort();
    found
}

#[tokio::test]
async fn a_text_needs_half_of_the_words_of_a_question() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:homer", "Homer").await;
    let two = s
        .fact("person:homer", "the quuxwort sits beside the zarbleflux")
        .await;
    let one = s.fact("person:homer", "the quuxwort is on its own").await;

    let four = json!({"query": "quuxwort zarbleflux mimblewort plonkett"});
    assert_eq!(claims(&s, four).await, vec![two.clone()], "two of four");
    let three = json!({"query": "quuxwort zarbleflux mimblewort"});
    assert_eq!(claims(&s, three).await, vec![two.clone()], "two of three");
    let single = json!({"query": "quuxwort"});
    assert_eq!(claims(&s, single).await, vec![two, one], "one of one");

    s.wrap("asked for a text with words half remembered").await;
}

#[tokio::test]
async fn a_handle_needs_every_part_of_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    s.add("person:maude", "Maude").await;

    let found = hits(&s, json!({"query": "person:milhouse", "limit": 50})).await;
    assert!(
        found.iter().any(|hit| hit["id"] == "person:milhouse"),
        "the thing that was asked for: {found:?}"
    );
    assert!(
        !found.iter().any(|hit| hit["id"] == "person:maude"),
        "another thing of the same kind is no hit: {found:?}"
    );

    s.wrap("asked for one person by handle").await;
}

/// A handle says nothing about who that is, and a question may use the nickname, so a claim comes
/// with every name of the thing it is about.
#[tokio::test]
async fn a_claim_is_found_with_every_name_of_the_thing_it_is_about() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    let names = json!({"handle": "person:milhouse", "aliases": ["Thrillhouse"]});
    s.call("update_entity", names).await;
    s.fact("person:milhouse", "waters the lawn").await;

    let found = hits(&s, json!({"query": "lawn"})).await;
    assert_eq!(
        found[0]["parent"],
        json!({
            "id": "person:milhouse",
            "type": "Person",
            "name": "Milhouse",
            "alternateName": ["Thrillhouse"],
        }),
        "{found:?}"
    );

    s.wrap("asked who waters the lawn").await;
}

#[tokio::test]
async fn a_question_without_a_word_beside_a_filter_answers_by_the_filter() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:milhouse", "Milhouse").await;
    s.add("person:maude", "Maude").await;
    s.fact("person:milhouse", "waters the lawn").await;
    let hers = s.fact("person:maude", "feeds the cat").await;

    let asked = json!({"query": "- : (", "subject": "person:maude"});
    assert_eq!(claims(&s, asked).await, vec![hers]);

    s.wrap("asked with signs only").await;
}

#[tokio::test]
async fn a_filter_on_claims_brings_no_record_that_the_build_ships() {
    // The instance holds no claim but the one this story writes.
    let story = Story::begin_with_nothing_written().await;
    let s = story.as_bot("bot:assistant").await.asking_whole();
    s.add("person:maude", "Maude").await;
    let written = s.fact("person:maude", "feeds the cat").await;

    let found = hits(&s, json!({"status": "active", "limit": 100})).await;
    let addresses: Vec<&Value> = found.iter().map(|hit| &hit["address"]).collect();
    assert_eq!(addresses, vec![&json!(written)], "{found:?}");

    s.wrap("listed the claims").await;
}
