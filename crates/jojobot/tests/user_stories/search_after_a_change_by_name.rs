//! "We renamed it. Can I still find everything that was about it?"
//!
//! A thing's name moves, or two entries become one. A claim, a page, a message
//! and a run entry that link it are then found by the name it wears now, each
//! one time, and the old name no longer finds them.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// One word of each record that links the thing: a claim, a page, a message and
/// a run entry. None of them is a name.
const LINKING: [&str; 4] = ["descaled", "gasket", "crate", "varnished"];

/// Every hit of a search that reaches mail too.
pub(super) async fn hits(s: &Session, query: &str) -> Vec<Value> {
    let answer = s
        .call("search", json!({"query": query, "include_mail": true}))
        .await
        .json();
    answer["results"]
        .as_array()
        .unwrap_or_else(|| panic!("a search answers with results: {answer}"))
        .clone()
}

/// How many hits carry `word`.
pub(super) fn carrying(hits: &[Value], word: &str) -> usize {
    hits.iter()
        .filter(|hit| hit.to_string().contains(word))
        .count()
}

/// The four records that link `thing:gamma`, the run of the last one wrapped.
async fn four_links_to_gamma(story: &Story, s: Session) -> Session {
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:kettle", "Kettle").await;
    s.add("document:kappa", "Kappa").await;
    s.add("bot:sigma", "Sigma").await;
    s.fact("thing:kettle", "descaled beside @thing:gamma").await;
    s.call(
        "put_document",
        json!({"document": "document:kappa",
               "markdown": "## Care\n\nThe gasket of @thing:gamma is new.\n"}),
    )
    .await;
    s.post("bot:sigma", "a note", "the crate for @thing:gamma came")
        .await;
    s.journal("varnished the stand of @thing:gamma").await;
    s.wrap("noted four things").await;
    // A hit served before is served in full again, so a count reads every hit.
    story.session().await.asking_whole()
}

/// Each linking record is found by `name`, one time.
async fn found_by(s: &Session, name: &str) {
    let found = hits(s, name).await;
    for word in LINKING {
        assert_eq!(carrying(&found, word), 1, "{name} and {word}: {found:?}");
    }
}

/// No linking record is found by `name`.
async fn not_found_by(s: &Session, name: &str) {
    let found = hits(s, name).await;
    for word in LINKING {
        assert_eq!(carrying(&found, word), 0, "{name} and {word}: {found:?}");
    }
}

fn entity_hits(hits: &[Value], handle: &str) -> usize {
    hits.iter()
        .filter(|hit| hit["hit"] == "entity" && hit["id"] == handle)
        .count()
}

#[tokio::test]
async fn a_renamed_thing_and_everything_that_links_it_are_found_by_the_new_name_only() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = four_links_to_gamma(&story, s).await;
    found_by(&s, "gamma").await;
    not_found_by(&s, "omega").await;

    s.call(
        "rename_entity",
        json!({"handle": "thing:gamma", "to": "thing:omega"}),
    )
    .await;
    s.call(
        "update_entity",
        json!({"handle": "thing:omega", "name": "Omega"}),
    )
    .await;

    found_by(&s, "omega").await;
    not_found_by(&s, "gamma").await;
    assert_eq!(entity_hits(&hits(&s, "omega").await, "thing:omega"), 1);
    assert_eq!(carrying(&hits(&s, "gamma").await, "thing:omega"), 0);
}

#[tokio::test]
async fn after_a_merge_the_name_that_stays_finds_what_linked_either_one() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    let s = four_links_to_gamma(&story, s).await;
    s.add("thing:omega", "Omega").await;
    s.fact("thing:gamma", "oiled on the hinge").await;
    not_found_by(&s, "omega").await;

    s.call(
        "merge_entities",
        json!({"duplicate": "thing:gamma", "survivor": "thing:omega",
               "reason": "entered twice"}),
    )
    .await;

    found_by(&s, "omega").await;
    // The claim of the merged thing is found, under the one that stays.
    let found = hits(&s, "oiled").await;
    assert_eq!(carrying(&found, "oiled"), 1, "{found:?}");
    assert_eq!(carrying(&found, "thing:omega"), 1, "{found:?}");
    assert_eq!(entity_hits(&hits(&s, "omega").await, "thing:omega"), 1);
}

#[tokio::test]
async fn a_folded_things_page_does_not_carry_the_links_of_the_one_it_was_folded_into() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("document:gamma", "Gamma").await;
    s.add("document:omega", "Omega").await;
    s.add("thing:kettle", "Kettle").await;
    s.call(
        "put_document",
        json!({"document": "document:gamma", "markdown": "## Care\n\nMind the gasket.\n"}),
    )
    .await;
    s.call(
        "capture",
        json!({"subject": "document:omega", "content": "lives by the stove",
               "shape": "about", "object": "thing:kettle",
               "provenance": "testimony"}),
    )
    .await;
    s.call(
        "merge_entities",
        json!({"duplicate": "document:gamma", "survivor": "document:omega",
               "reason": "entered twice"}),
    )
    .await;

    let found = hits(&s, "gasket").await;
    assert_eq!(carrying(&found, "gasket"), 1, "{found:?}");
    assert_eq!(carrying(&found, "thing:kettle"), 0, "{found:?}");
}

#[tokio::test]
async fn a_link_to_a_thing_made_later_is_found_by_that_things_name_once_it_is_made() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("bot:sigma", "Sigma").await;
    s.post("bot:sigma", "a note", "the crate for @thing:delta came")
        .await;
    assert_eq!(carrying(&hits(&s, "theodolite").await, "crate"), 0);

    s.add("thing:delta", "Theodolite").await;

    let found = hits(&s, "theodolite").await;
    assert_eq!(carrying(&found, "crate"), 1, "{found:?}");
}

#[tokio::test]
async fn a_word_edited_away_finds_nothing_on_a_page_or_in_the_focus_of_a_run() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("document:kappa", "Kappa").await;
    s.call(
        "put_document",
        json!({"document": "document:kappa", "markdown": "Mind the gasket.\n"}),
    )
    .await;
    s.call("journal", json!({"entry": "started", "focus": "soldering"}))
        .await;
    s.call("journal", json!({"entry": "moved on", "focus": "painting"}))
        .await;
    s.wrap("two jobs").await;
    let s = story.session().await.asking_whole();
    assert_eq!(carrying(&hits(&s, "gasket").await, "gasket"), 1);

    let shown = s
        .call("read_document", json!({"document": "document:kappa"}))
        .await
        .json();
    s.call(
        "update_fact",
        json!({"address": shown["addresses"][0], "content": "Mind the hinge."}),
    )
    .await;

    assert_eq!(hits(&s, "gasket").await, Vec::<Value>::new());
    assert_eq!(carrying(&hits(&s, "hinge").await, "hinge"), 1);
    let sessions = |found: Vec<Value>| found.iter().filter(|h| h["hit"] == "session").count();
    assert_eq!(sessions(hits(&s, "painting").await), 1);
    assert_eq!(sessions(hits(&s, "soldering").await), 0);
}
