//! "Which of these did you work out yourself, what points where, and what else is like this?"
//!
//! A search over claims says how far each is to be trusted and follows the links they draw. A
//! read of one thing offers the things that are alike and not joined yet.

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

/// The things a read of `subject` offers as alike, sorted.
async fn offered(s: &Session, subject: &str) -> Vec<String> {
    let read = s
        .call("recall", json!({"subject": subject, "reship": true}))
        .await
        .json();
    let mut ids: Vec<String> = read["related"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|thing| thing["id"].as_str().expect("an id").to_string())
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn a_worked_out_claim_ranks_below_what_it_rests_on_and_says_if_that_stands() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    let told = s
        .fact(
            "person:maude",
            "the quuxwort was put back on the high shelf behind the old tin of green paint",
        )
        .await;
    // The shorter claim matches the word better, and still comes second.
    let worked_out = s
        .call(
            "capture",
            json!({"subject": "person:maude", "content": "quuxwort",
                   "provenance": "inference", "derived_from": told}),
        )
        .await
        .field("address");

    let asked = json!({"query": "quuxwort", "reship": true});
    let found = hits(&s, asked.clone()).await;
    let order: Vec<&Value> = found.iter().map(|hit| &hit["address"]).collect();
    assert_eq!(order, [&json!(told), &json!(worked_out)], "{found:?}");
    assert_eq!(found[1]["source_standing"], "stands", "{found:?}");
    assert_eq!(found[0]["source_standing"], Value::Null, "{found:?}");

    s.supersede(&told).await;

    let found = hits(&s, asked).await;
    let derived = found
        .iter()
        .find(|hit| hit["address"] == json!(worked_out))
        .unwrap_or_else(|| panic!("the worked out claim is a hit: {found:?}"));
    assert_eq!(derived["source_standing"], "archived", "{found:?}");

    s.wrap("asked what was worked out").await;
}

#[tokio::test]
async fn a_filter_on_who_backs_a_claim_or_how_sure_it_is_brings_claims_only() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Quuxwort").await;
    s.add("bot:omega", "Omega").await;
    s.call(
        "set_charter",
        json!({"bot": "bot:omega", "prose": "Polish the quuxwort."}),
    )
    .await;
    let told = s.fact("thing:gamma", "quuxwort by the door").await;
    let guessed = s
        .call(
            "capture",
            json!({"subject": "thing:gamma", "content": "quuxwort may be brass",
                   "provenance": "inference"}),
        )
        .await
        .field("address");

    // Without a filter the thing and the page are hits too.
    let all = hits(&s, json!({"query": "quuxwort", "limit": 20})).await;
    for kind in ["entity", "prose", "fact"] {
        assert!(all.iter().any(|hit| hit["hit"] == kind), "{kind}: {all:?}");
    }

    for (filter, wanted) in [
        (json!({"provenance": "testimony"}), &told),
        (json!({"standing": "open"}), &guessed),
    ] {
        let mut asked = json!({"query": "quuxwort", "limit": 20, "reship": true});
        for (key, value) in filter.as_object().expect("a filter is an object") {
            asked[key] = value.clone();
        }
        let found = hits(&s, asked).await;
        let addresses: Vec<&Value> = found.iter().map(|hit| &hit["address"]).collect();
        assert_eq!(addresses, [&json!(wanted)], "{filter}: {found:?}");
    }

    s.wrap("asked how far to trust it").await;
}

#[tokio::test]
async fn an_edge_of_one_shape_does_not_find_a_claim_that_draws_another() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("person:maude", "Maude").await;
    s.add("place:leftorium", "Leftorium").await;
    let there = s
        .fact_about(
            "person:maude",
            "stands there",
            "location",
            "place:leftorium",
        )
        .await;
    let about = s
        .fact_about("person:maude", "talks of it", "about", "place:leftorium")
        .await;

    let edge = |edge: Value| json!({"edge": edge, "reship": true});
    let any = claims(&s, edge(json!({"object": "place:leftorium"}))).await;
    assert_eq!(any, [there.clone(), about]);
    let located = edge(json!({"object": "place:leftorium", "shape": "location"}));
    assert_eq!(claims(&s, located).await, [there]);

    s.wrap("asked who is there").await;
}

#[tokio::test]
async fn a_link_held_in_a_field_is_found_under_the_name_its_target_wears_now() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let s = s.asking_whole();
    s.add("thing:gamma", "Gamma").await;
    s.add("thing:kettle", "Kettle").await;
    let keeps = s
        .call(
            "capture",
            json!({"subject": "thing:kettle", "content": "is kept somewhere",
                   "provenance": "testimony", "sets": {"keeper": "thing:gamma"}}),
        )
        .await
        .field("address");

    s.call(
        "rename_entity",
        json!({"handle": "thing:gamma", "to": "thing:omega"}),
    )
    .await;

    let asked = json!({"edge": {"object": "thing:omega"}, "reship": true});
    assert_eq!(claims(&s, asked).await, [keeps]);

    s.wrap("asked what the renamed thing keeps").await;
}

#[tokio::test]
async fn at_most_three_alike_things_are_offered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:alpha", "Alpha").await;
    s.fact("topic:alpha", "quuxwort zarbleflux mimblewort plonkett")
        .await;
    for (handle, name, word) in [
        ("thing:gamma", "Gamma", "quuxwort"),
        ("thing:delta", "Delta", "zarbleflux"),
        ("thing:kappa", "Kappa", "mimblewort"),
        ("thing:sigma", "Sigma", "plonkett"),
    ] {
        s.add(handle, name).await;
        s.fact(handle, word).await;
    }

    let alike = offered(&s, "topic:alpha").await;
    assert_eq!(alike.len(), 3, "four are alike: {alike:?}");

    s.wrap("asked what else is like it").await;
}

#[tokio::test]
async fn a_thing_that_the_page_already_links_is_not_offered() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:omega", "Omega").await;
    s.add("thing:gamma", "Gamma").await;
    s.fact("bot:omega", "keeps the quuxwort dry").await;
    s.fact("thing:gamma", "a quuxwort in a tin").await;
    assert_eq!(offered(&s, "bot:omega").await, ["thing:gamma"]);

    s.call(
        "set_charter",
        json!({"bot": "bot:omega", "prose": "See @thing:gamma."}),
    )
    .await;

    assert_eq!(offered(&s, "bot:omega").await, Vec::<String>::new());

    s.wrap("linked it on the page").await;
}

/// The assistant's shipped charter says "paralysis", and nothing else here does until somebody
/// writes it.
#[tokio::test]
async fn the_shipped_text_of_a_bot_relates_nothing_and_a_written_one_does() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("topic:alpha", "Alpha").await;
    s.fact("topic:alpha", "too many gutters bring paralysis")
        .await;
    assert_eq!(offered(&s, "topic:alpha").await, Vec::<String>::new());

    s.call(
        "set_charter",
        json!({"bot": "bot:assistant", "prose": "Watch for paralysis over gutters."}),
    )
    .await;

    assert_eq!(offered(&s, "topic:alpha").await, ["bot:assistant"]);

    s.wrap("asked what the assistant's page is like").await;
}
