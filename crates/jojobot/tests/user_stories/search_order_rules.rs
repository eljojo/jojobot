//! "Several things match. Which one do I read first?"

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn hits(s: &Session, asked: Value) -> Vec<Value> {
    s.call("search", asked).await.json()["results"]
        .as_array()
        .expect("a search answers with results")
        .clone()
}

/// The addresses of the claims that are hits, in the order of the answer.
async fn ranked(s: &Session, asked: Value) -> Vec<String> {
    hits(s, asked)
        .await
        .iter()
        .filter(|hit| hit["hit"] == "fact")
        .map(|hit| hit["address"].as_str().expect("an address").to_string())
        .collect()
}

async fn dated(s: &Session, content: &str, recorded: &str, happened: &str) -> String {
    s.call(
        "capture",
        json!({"subject": "person:maude", "content": content, "provenance": "testimony",
               "recorded_at": recorded, "happened_at": happened}),
    )
    .await
    .field("address")
}

const LONG: &str = "was put back on the high shelf behind the old tin of green paint";

#[tokio::test]
async fn a_named_clock_leads_the_match_score() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;

    // The short claim has the stronger score. The long claim happened later.
    let short = dated(&s, "drizzlecog", "2026-03-10", "2026-04-01").await;
    let long = dated(
        &s,
        &format!("the drizzlecog {LONG}"),
        "2026-01-10",
        "2026-04-20",
    )
    .await;
    let asked = json!({"query": "drizzlecog"});
    assert_eq!(
        ranked(&s, asked).await,
        vec![short.clone(), long.clone()],
        "no clock: the score leads"
    );
    let asked = json!({"query": "drizzlecog", "clock": "happened_at"});
    assert_eq!(ranked(&s, asked).await, vec![long, short], "happened_at");

    // The long claim was recorded later.
    let short = dated(&s, "plonkett", "2026-01-10", "2026-01-10").await;
    let long = dated(
        &s,
        &format!("the plonkett {LONG}"),
        "2026-03-10",
        "2026-01-10",
    )
    .await;
    let asked = json!({"query": "plonkett"});
    assert_eq!(
        ranked(&s, asked).await,
        vec![short.clone(), long.clone()],
        "no clock: the score leads"
    );
    let asked = json!({"query": "plonkett", "clock": "recorded_on"});
    assert_eq!(ranked(&s, asked).await, vec![long, short], "recorded_on");

    s.wrap("asked by the day things happened").await;
}

#[tokio::test]
async fn claims_of_one_day_under_a_named_clock_go_by_the_score() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let long = dated(
        &s,
        &format!("the snurfle {LONG}"),
        "2026-02-02",
        "2026-02-02",
    )
    .await;
    let short = dated(&s, "snurfle", "2026-02-02", "2026-02-02").await;

    let asked = json!({"query": "snurfle", "clock": "recorded_on"});
    assert_eq!(ranked(&s, asked).await, vec![short, long]);

    s.wrap("asked for one day").await;
}

#[tokio::test]
async fn of_two_equal_claims_the_later_day_leads() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let older = dated(&s, "the mimblewort jar is red", "2026-01-01", "2026-01-01").await;
    let newer = dated(&s, "the mimblewort jar is tan", "2026-03-01", "2026-03-01").await;

    let asked = json!({"query": "mimblewort"});
    assert_eq!(ranked(&s, asked).await, vec![newer, older]);

    s.wrap("asked for two claims that match alike").await;
}

#[tokio::test]
async fn a_run_comes_after_every_claim() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    s.call("journal", json!({"entry": "gribblet", "focus": "gribblet"}))
        .await;
    let old = s
        .fact("person:maude", &format!("the gribblet {LONG}"))
        .await;
    s.supersede(&old).await;
    s.fact("person:maude", &format!("a second gribblet {LONG}"))
        .await;

    let found = hits(&s, json!({"query": "gribblet", "limit": 20})).await;
    let kinds: Vec<&str> = found
        .iter()
        .map(|hit| hit["hit"].as_str().expect("a kind of hit"))
        .collect();
    let first_run = kinds
        .iter()
        .position(|kind| *kind == "session")
        .unwrap_or_else(|| panic!("the run is a hit: {found:?}"));
    assert_eq!(
        kinds.iter().filter(|kind| **kind == "fact").count(),
        2,
        "the current claim and the archived one: {found:?}"
    );
    assert!(
        kinds[first_run..].iter().all(|kind| *kind == "session"),
        "nothing follows a run but runs: {found:?}"
    );

    s.wrap("asked for a word from a run").await;
}
