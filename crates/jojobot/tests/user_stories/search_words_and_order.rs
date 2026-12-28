//! "I asked in my own words. What did it take them to mean, and what did it put first?"
//!
//! The words of a question are words and no more than words. Among what matches, more words
//! lead, and equal answers are served in one order.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn hits(s: &Session, asked: Value) -> Vec<Value> {
    s.call("search", asked).await.json()["results"]
        .as_array()
        .expect("a search answers with results")
        .clone()
}

/// The addresses of the claims that are hits, in the order of the answer.
async fn claims(s: &Session, asked: Value) -> Vec<String> {
    hits(s, asked)
        .await
        .iter()
        .filter(|hit| hit["hit"] == "fact")
        .map(|hit| hit["address"].as_str().expect("an address").to_string())
        .collect()
}

async fn dated(s: &Session, content: &str, day: &str) -> String {
    s.call(
        "capture",
        json!({"subject": "person:maude", "content": content, "provenance": "testimony",
               "recorded_at": day, "happened_at": day}),
    )
    .await
    .field("address")
}

#[tokio::test]
async fn signs_in_a_question_are_no_syntax() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let claim = s
        .fact("person:maude", "the quuxwort sits beside the zarbleflux")
        .await;

    // Read as syntax, each of these would leave the claim out or be refused.
    for asked in [
        "-zarbleflux quuxwort",
        "nothing:quuxwort",
        "\"zarbleflux quuxwort\"",
        "(quuxwort AND zarbleflux)",
    ] {
        assert_eq!(
            claims(&s, json!({"query": asked, "reship": true})).await,
            vec![claim.clone()],
            "{asked}"
        );
    }

    s.wrap("asked with signs among the words").await;
}

#[tokio::test]
async fn a_word_of_today_and_a_word_of_an_earlier_wording_find_a_claim_together() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let claim = s.fact("person:maude", "keeps the quuxwort").await;
    s.call(
        "update_fact",
        json!({"address": claim, "content": "keeps the zarbleflux"}),
    )
    .await;

    // Two of these three words are needed, and today's wording holds one.
    let asked = "quuxwort zarbleflux mimblewort";
    assert_eq!(
        claims(&s, json!({"query": asked})).await,
        Vec::<String>::new()
    );
    assert_eq!(
        claims(&s, json!({"query": asked, "include_history": true})).await,
        vec![claim]
    );

    s.wrap("asked with a word the claim no longer says").await;
}

#[tokio::test]
async fn more_words_found_leads_whatever_the_clock_says() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let both = dated(&s, "the quuxwort and the zarbleflux", "2026-01-10").await;
    let one = dated(&s, "the quuxwort", "2026-03-10").await;

    for clock in ["happened_at", "recorded_on"] {
        let asked = json!({"query": "quuxwort zarbleflux", "clock": clock, "reship": true});
        assert_eq!(
            claims(&s, asked).await,
            vec![both.clone(), one.clone()],
            "{clock}"
        );
    }

    s.wrap("asked for two words under a clock").await;
}

#[tokio::test]
async fn a_filter_without_a_word_brings_pages_then_claims_then_things() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("bot:omega", "Omega").await;
    s.call(
        "set_charter",
        json!({"bot": "bot:omega", "prose": "Polish the quuxwort."}),
    )
    .await;
    s.fact("bot:omega", "keeps the quuxwort").await;

    let found = hits(&s, json!({"kind": "bot", "limit": 50})).await;
    let mut kinds: Vec<&str> = found
        .iter()
        .map(|hit| hit["hit"].as_str().expect("a kind of hit"))
        .collect();
    kinds.dedup();
    assert_eq!(kinds, ["prose", "fact", "entity"], "{found:?}");

    s.wrap("listed the bots").await;
}

#[tokio::test]
async fn a_search_without_a_word_brings_mail_first_newest_first() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:sigma", "Sigma").await;
    otto.fact("bot:sigma", "keeps the quuxwort").await;
    let sigma = story.as_bot("bot:sigma").await.asking_whole();
    let mut newest_first = Vec::new();
    for _ in 0..3 {
        newest_first.insert(
            0,
            otto.post("bot:sigma", "a note", "the kiln is cold").await,
        );
    }

    // A search that chooses a clock ranks by another part of the key than one that does not.
    for clock in [None, Some("recorded_on"), Some("happened_at")] {
        let mut asked = json!({"query": "*", "include_mail": true, "limit": 50, "reship": true});
        if let Some(clock) = clock {
            asked["clock"] = json!(clock);
        }
        let found = hits(&sigma, asked).await;
        let first: Vec<&str> = found
            .iter()
            .take_while(|hit| hit["hit"] == "message")
            .map(|hit| hit["id"].as_str().expect("an id"))
            .collect();
        assert_eq!(first, newest_first, "{clock:?}: {found:?}");
        assert!(found.len() > first.len(), "{clock:?}: {found:?}");
    }
}

#[tokio::test]
async fn equal_messages_come_oldest_first() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await.asking_whole();
    let mut sent = Vec::new();
    for _ in 0..3 {
        sent.push(otto.post("bot:sigma", "a note", "the kiln is cold").await);
    }

    let found = hits(&sigma, json!({"query": "kiln", "include_mail": true})).await;
    let ids: Vec<&str> = found.iter().filter_map(|hit| hit["id"].as_str()).collect();
    assert_eq!(ids, sent, "{found:?}");
}

#[tokio::test]
async fn two_entries_of_a_run_that_say_the_same_are_one_hit() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.journal("swept the kiln").await;
    otto.journal("swept the kiln").await;
    otto.journal("oiled the kiln").await;
    otto.wrap("done").await;

    let later = story.as_bot("bot:otto").await.asking_whole();
    let found = hits(&later, json!({"query": "kiln", "limit": 20})).await;
    let mut said: Vec<&str> = found
        .iter()
        .filter(|hit| hit["hit"] == "session")
        .map(|hit| hit["snippet"].as_str().expect("a snippet"))
        .filter(|snippet| snippet.contains("kiln"))
        .collect();
    said.sort_unstable();
    assert_eq!(said, ["oiled the kiln", "swept the kiln"], "{found:?}");
}
