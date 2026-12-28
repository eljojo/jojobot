//! "I remember what I call it, or what it points at. Show me what goes with that."
//!
//! A search finds a thing by any of its names, follows the links a claim draws, and keeps its
//! filters true of the memory as it stands now.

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

/// The handle of a thing hit, or nothing for another kind of hit.
fn thing(hit: &Value) -> Option<&str> {
    (hit["hit"] == "entity").then(|| hit["id"].as_str().expect("an id"))
}

#[tokio::test]
async fn another_name_of_a_thing_finds_it_first_and_finds_its_claims() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.call(
        "add_entity",
        json!({"kind": "person", "handle": "milhouse", "name": "Milhouse",
               "aliases": ["Quuxwort"], "source": "user-named"}),
    )
    .await;
    s.add("thing:gamma", "Gamma").await;
    let about_gamma = s
        .fact("thing:gamma", "quuxwort quuxwort quuxwort quuxwort")
        .await;
    let about_him = s.fact("person:milhouse", "waters the lawn").await;

    // The claim says the word four times, and the thing that is called by it still leads.
    let found = hits(
        &s,
        json!({"query": "quuxwort", "limit": 20, "reship": true}),
    )
    .await;
    assert_eq!(thing(&found[0]), Some("person:milhouse"), "{found:?}");

    // His own name is no word of the claim's text, and the claim is found by it.
    let by_alias = json!({"query": "quuxwort lawn", "limit": 20, "reship": true});
    let found = claims(&s, by_alias).await;
    assert!(found.contains(&about_him), "{found:?}");
    assert!(found.contains(&about_gamma), "{found:?}");

    s.wrap("asked by another name").await;
}

#[tokio::test]
async fn one_finds_many_and_many_find_one() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let one = s.fact("person:maude", "mended the kettle").await;
    let many = s.fact("person:maude", "bought two lanterns").await;

    assert_eq!(claims(&s, json!({"query": "kettles"})).await, [one]);
    assert_eq!(claims(&s, json!({"query": "lantern"})).await, [many]);

    s.wrap("asked in the other number").await;
}

#[tokio::test]
async fn words_that_two_records_hold_apart_do_not_add_up() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    s.fact("person:maude", "the quuxwort").await;
    s.fact("person:maude", "the zarbleflux").await;

    // Two of the three words are needed, and no one record holds two.
    let asked = json!({"query": "quuxwort zarbleflux mimblewort"});
    assert_eq!(claims(&s, asked).await, Vec::<String>::new());

    s.wrap("asked for words that stand apart").await;
}

#[tokio::test]
async fn a_handle_that_no_thing_has_brings_no_other_thing_first() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:kettle", "Kettle").await;

    let found = hits(&s, json!({"query": "thing:omega", "limit": 20})).await;
    assert_eq!(found.iter().find_map(thing), None, "{found:?}");

    s.wrap("asked for a handle that is not there").await;
}

#[tokio::test]
async fn a_hit_carries_the_links_of_its_own_thing_and_of_no_other() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("place:leftorium", "Leftorium").await;
    s.add("org:contract-guild", "Contract Guild").await;
    s.add("thing:gamma", "Quuxwort").await;
    s.add("bot:omega", "Omega").await;
    s.call(
        "set_charter",
        json!({"bot": "bot:omega", "prose": "Polish the quuxwort."}),
    )
    .await;
    s.fact_about("thing:gamma", "is kept", "location", "place:leftorium")
        .await;
    s.fact_about("bot:omega", "belongs", "membership", "org:contract-guild")
        .await;

    let asked = json!({"query": "quuxwort", "include_links": true, "limit": 20, "reship": true});
    let found = hits(&s, asked).await;
    let edges = |kind: &str| {
        let hit = found.iter().find(|hit| hit["hit"] == kind);
        hit.unwrap_or_else(|| panic!("a {kind} hit: {found:?}"))["edges"].clone()
    };
    assert_eq!(
        edges("entity"),
        json!([{"type": "location", "object": "place:leftorium"}]),
        "{found:?}"
    );
    assert_eq!(
        edges("prose"),
        json!([{"type": "membership", "object": "org:contract-guild"}]),
        "{found:?}"
    );

    s.wrap("asked what each is joined to").await;
}

#[tokio::test]
async fn a_type_asked_for_keeps_out_a_thing_named_outright_and_is_read_as_declared_now() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.call(
        "add_entity",
        json!({"kind": "thing", "handle": "kettle", "name": "Kettle",
               "source": "user-named", "sets": {"color": "red"}}),
    )
    .await;
    let declare = |key: &str| json!({"name": "outing", "fields": [{"key": key, "holds": "text"}]});
    s.call("declare_type", declare("color")).await;

    let asked = json!({"query": "gamma", "answers_type": "outing", "reship": true});
    let found = hits(&s, asked).await;
    assert_eq!(found.iter().find_map(thing), None, "{found:?}");

    let by_type = json!({"answers_type": "outing", "reship": true});
    let found = hits(&s, by_type.clone()).await;
    let things: Vec<&str> = found.iter().filter_map(thing).collect();
    assert_eq!(things, ["thing:kettle"], "{found:?}");

    s.call("declare_type", declare("weather")).await;
    let found = hits(&s, by_type).await;
    assert_eq!(found.iter().find_map(thing), None, "{found:?}");

    s.wrap("asked for one type of thing").await;
}

#[tokio::test]
async fn a_worked_out_claim_still_names_its_source_after_the_source_moves() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:delta", "Delta").await;
    s.add("thing:kappa", "Kappa").await;
    let told = s.fact("thing:gamma", "painted vermilion").await;
    s.call(
        "capture",
        json!({"subject": "thing:delta", "content": "quuxwort",
               "provenance": "inference", "derived_from": told}),
    )
    .await;
    let source = async || {
        let asked = json!({"query": "quuxwort", "include_links": true, "reship": true});
        let found = hits(&s, asked).await;
        let hit = &found[0];
        (
            hit["derived_from"].as_str().map(str::to_string),
            hit["source_standing"].clone(),
        )
    };
    assert_eq!(source().await, (Some(told.clone()), json!("stands")));

    s.call(
        "rename_entity",
        json!({"handle": "thing:gamma", "to": "thing:omega"}),
    )
    .await;
    let renamed = told.replace("thing:gamma", "thing:omega");
    assert_eq!(source().await, (Some(renamed), json!("stands")));

    s.call(
        "merge_entities",
        json!({"duplicate": "thing:omega", "survivor": "thing:kappa"}),
    )
    .await;
    let (address, standing) = source().await;
    assert_eq!(standing, json!("stands"), "{address:?}");
    assert!(
        address
            .as_deref()
            .is_some_and(|address| address.starts_with("thing:kappa#")),
        "{address:?}"
    );

    s.wrap("asked where a claim came from").await;
}

#[tokio::test]
async fn a_word_amended_out_of_a_run_finds_nothing_and_the_new_one_finds_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.call(
        "journal",
        json!({"entry": "mended the quuxwort", "focus": "mending"}),
    )
    .await;
    let runs = async |word: &str| {
        let found = hits(&s, json!({"query": word, "reship": true})).await;
        found.iter().filter(|hit| hit["hit"] == "session").count()
    };
    assert_eq!(runs("quuxwort").await, 1);

    s.call("amend_journal", json!({"entry": "mended the zarbleflux"}))
        .await;

    assert_eq!(runs("quuxwort").await, 0);
    assert_eq!(runs("zarbleflux").await, 1);

    s.wrap("changed what the run says").await;
}
