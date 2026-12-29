//! What a search finds after a thing got another name, and what it finds when the question holds no
//! word. Each was found by an outside reader of the new index of words.

use serde_json::{Value, json};

use super::dsl::Story;

fn hits(found: &Value) -> Vec<&str> {
    let results = found["results"].as_array().expect("a list of hits");
    results
        .iter()
        .filter(|hit| hit["hit"] == "entity")
        .map(|hit| hit["id"].as_str().expect("a hit names its thing"))
        .collect()
}

/// **A thing is found by its new handle as soon as it wears it**, with nothing else written.
#[tokio::test]
async fn a_thing_given_another_handle_alone_is_found_by_it() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:milhouse", "Milhouse").await;
    s.call("search", json!({"query": "milhouse"})).await;
    s.call(
        "rename_entity",
        json!({"handle": "person:milhouse", "to": "person:rod-flanders"}),
    )
    .await;
    let found = s
        .call(
            "search",
            json!({"query": "person:rod-flanders", "reship": true}),
        )
        .await;
    assert_eq!(
        hits(&found.json()),
        ["person:rod-flanders"],
        "{}",
        found.raw()
    );
}

/// **A merged thing is one hit**, and it counts as one.
#[tokio::test]
async fn a_merged_thing_is_found_once() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:apu", "Apu").await;
    s.add("person:kenny", "Kenny").await;
    s.call("search", json!({"kind": "person"})).await;
    s.merge_entities("person:kenny", "person:apu", "the same person", None)
        .await;
    let asked = json!({"kind": "person", "limit": 20, "reship": true});
    let found = s.call("search", asked).await;
    let found = found.json();
    let apu = hits(&found).into_iter().filter(|id| *id == "person:apu");
    assert_eq!(apu.count(), 1, "{found}");
    assert!(!hits(&found).contains(&"person:kenny"), "{found}");
    let shown = found["results"].as_array().expect("a list of hits").len();
    assert_eq!(found["total"], shown, "{found}");
}

/// **Mail is found by the name its sender and its reader wear today.**
#[tokio::test]
async fn mail_is_found_by_the_name_a_bot_wears_now() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    let id = s.post("gamma", "The kiln", "the glaze is dry").await;
    s.find_including_mail("glaze").await;
    let gamma = story.as_bot("bot:gamma").await;
    s.call(
        "rename_entity",
        json!({"handle": "bot:gamma", "to": "bot:omega"}),
    )
    .await;
    for reader in [&s, &gamma] {
        let found = reader.find_including_mail("omega").await.json();
        let results = found["results"].as_array().expect("a list of hits");
        assert!(
            results.iter().any(|hit| hit["id"] == id.as_str()),
            "{found}"
        );
    }
}

/// **The build's own records are no hits.** The shipped views are found as things.
#[tokio::test]
async fn a_shipped_view_is_found_as_a_thing_and_brings_no_empty_claim() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for asked in [
        json!({"kind": "view", "limit": 20, "reship": true}),
        json!({"query": "loops", "limit": 20, "reship": true}),
        json!({"status": "active", "limit": 20, "reship": true}),
    ] {
        let found = s.call("search", asked).await.json();
        let results = found["results"].as_array().expect("a list of hits");
        for hit in results.iter().filter(|hit| hit["hit"] == "fact") {
            assert!(
                hit["content"].as_str().is_some_and(|said| !said.is_empty()),
                "{hit}"
            );
        }
    }
    let views = s
        .call(
            "search",
            json!({"kind": "view", "limit": 20, "reship": true}),
        )
        .await
        .json();
    assert!(hits(&views).contains(&"view:loops"), "{views}");
}

/// **A question with no word in it lets in what its filters let in.**
#[tokio::test]
async fn a_question_without_a_word_answers_by_its_filters() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    s.add("person:kenny", "Kenny").await;
    for sign in ["*", "?", "-"] {
        let asked = json!({"query": sign, "kind": "person", "limit": 20, "reship": true});
        let found = s.call("search", asked).await;
        assert!(
            hits(&found.json()).contains(&"person:kenny"),
            "{sign}: {}",
            found.raw()
        );
    }
}

/// **The page of a merged thing is still found by its words.** The merge leaves it with the thing
/// it was written on, and no other hit holds them.
#[tokio::test]
async fn the_page_of_a_merged_thing_is_found_by_its_words() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    let charter = json!({"bot": "bot:gamma", "prose": "Tends the marmalade tree."});
    s.call("set_charter", charter).await;
    story
        .as_bot("bot:assistant")
        .await
        .merge_entities("bot:gamma", "bot:delta", "the same bot", None)
        .await;
    let restarted = story.restarted().await;
    for s in [&s, &restarted.session_carried_from(&s).await] {
        let asked = json!({"query": "marmalade", "reship": true});
        let found = s.call("search", asked).await.json();
        let results = found["results"].as_array().expect("a list of hits");
        assert_eq!(results.len(), 1, "{found}");
        assert_eq!(results[0]["entity"]["id"], "bot:gamma", "{found}");
    }
}

/// **A text that names a thing merged twice is found by the name it is read with.**
#[tokio::test]
async fn a_thing_merged_twice_is_found_by_the_last_name() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    for (handle, name) in [
        ("person:apu", "Apu"),
        ("person:kenny", "Kenny"),
        ("person:milhouse", "Milhouse"),
        ("place:leftorium", "Leftorium"),
    ] {
        s.add(handle, name).await;
    }
    s.fact("place:leftorium", "the till is kept by @person:apu")
        .await;
    let mail = s
        .post("otto", "The till", "ask @person:apu for the key")
        .await;
    s.merge_entities("person:apu", "person:kenny", "the same person", None)
        .await;
    s.find_including_mail("kenny").await;
    s.merge_entities("person:kenny", "person:milhouse", "the same person", None)
        .await;
    let ask =
        |name: &str| json!({"query": name, "include_mail": true, "limit": 20, "reship": true});
    let found = s.call("search", ask("milhouse")).await.json();
    let results = found["results"].as_array().expect("a list of hits");
    assert!(
        results.iter().any(|hit| hit["id"] == mail.as_str()),
        "{found}"
    );
    let said = |hit: &&Value| hit["content"] == "the till is kept by @person:milhouse";
    assert_eq!(results.iter().filter(said).count(), 1, "{found}");
}
