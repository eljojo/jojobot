use crate::support::ui_board::*;
use crate::support::{browser, log_in, spawn_idp};
use crate::{served_tools, support};
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::search::Hit;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_query_api::SearchQuestion;
use std::net::SocketAddr;

/// **A search from the box lists what the search finds, and only that.** The
/// words are asked of the same search the bots use, with no asker, so the
/// operator sees everything. The positive and the negative are read from the
/// same page shape: a word the fixture holds finds the claim's subject and the
/// thing named by it, and a word nothing holds says so and links nothing.
#[tokio::test]
async fn a_search_from_the_box_lists_what_the_search_finds_and_only_that() {
    let (addr, ct, client, cookie) = signed_in().await;

    let found = read_text(&client, addr, "/ui/search?q=widgets", &cookie).await;
    assert!(
        found.contains("href=\"/person:alpha/topic:widgets/\""),
        "the thing the words name is a link to its page: {found}"
    );
    let claim = read_text(&client, addr, "/ui/search?q=stall", &cookie).await;
    assert!(
        claim.contains("The widget stall runs on Thursdays")
            && claim.contains("href=\"/person:alpha/topic:widgets/\""),
        "a claim found by its words is shown and links to the page it is about: {claim}"
    );

    let nothing = read_text(&client, addr, "/ui/search?q=tractor", &cookie).await;
    assert!(
        nothing.contains("id=\"nothing-found\"")
            && !nothing.contains("href=\"/person:alpha/topic:widgets/\""),
        "a word nothing holds finds nothing and links nothing: {nothing}"
    );
    ct.cancel();
}

/// **The search verb's own answer, asked over `/mcp` of the server under test**, so a case
/// about what the search page says takes its expected value from what the served verb says
/// and not from a helper the page itself calls.
async fn search_verb_answer(addr: SocketAddr, query: &str) -> serde_json::Value {
    use rmcp::ServiceExt;
    use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientInfo, Implementation};
    let transport =
        rmcp::transport::StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = ClientInfo::new(
        ClientCapabilities::default(),
        Implementation::new("ui-test", "0.0.1"),
    )
    .serve(transport)
    .await
    .expect("the verb's client connects");
    let result = client
        .call_tool(
            CallToolRequestParams::new("search".to_string()).with_arguments(
                serde_json::json!({ "query": query })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .expect("the search verb answers");
    let text = result
        .content
        .first()
        .and_then(|block| block.as_text())
        .map(|text| text.text.clone())
        .expect("the verb answers in text");
    client.cancel().await.ok();
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("the verb answers in JSON: {text}"))
}

/// **An empty search says when the index had not caught up**, in the words the search
/// verb's own answer carries, and not a bare "Nothing found." An index that has not
/// read the store holds only what this process wrote, so "nothing" may be "not yet".
/// Paired with a loaded index, where the same words find nothing and say nothing more.
#[tokio::test]
async fn an_empty_search_says_when_the_index_has_not_caught_up() {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_log_jojobot_searching(
        endpoints,
        &[READER],
        &idp,
        &seeded_log_board().await,
        "http",
        None,
        "",
        Clock::Real,
        Some(jojobot_domain::memory::search::Behind::Unscanned),
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    let behind = read_text(&client, addr, "/ui/search?q=tractor", &cookie).await;
    assert!(
        behind.contains("id=\"nothing-found\"") && behind.contains("id=\"search-behind\""),
        "an empty answer from an index that has not caught up says so: {behind}"
    );
    // The words are the search verb's own coverage note for the same index state, asked of
    // the served verb rather than of the helper the page calls.
    let verb = search_verb_answer(addr, "tractor").await;
    let note = verb["memory"]["note"]
        .as_str()
        .unwrap_or_else(|| panic!("the verb reports the index as behind: {verb}"));
    assert!(
        behind.contains(&jojobot_ui::pages::escape(note)),
        "the page carries the verb's coverage note: {note:?} in {behind}"
    );
    ct.cancel();

    // The pair: a loaded index finds nothing and adds no such line.
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let cookie = log_in(&client, addr, "/").await;
    let loaded = read_text(&client, addr, "/ui/search?q=tractor", &cookie).await;
    assert!(
        loaded.contains("id=\"nothing-found\"") && !loaded.contains("search-behind"),
        "a loaded index adds nothing to an empty answer: {loaded}"
    );
    ct.cancel();
}

/// **A thin answer carries the note that words are matched loosely, once, and a good
/// answer carries nothing more than it did.** The note is the search verb's own
/// `matching.note`, which the verb sends on an answer of fewer than three hits. Three
/// things named for one word are a good answer; none and one are thin.
#[tokio::test]
async fn a_thin_search_says_the_words_are_matched_loosely_once_and_a_good_one_does_not() {
    let board = seeded_log_board().await;
    for (handle, name) in [
        ("thing:delta", "Kiln furnace"),
        ("thing:epsilon", "Kiln brick"),
        ("thing:gamma", "Kiln glaze"),
        ("thing:omega", "Quartz mortar"),
    ] {
        board
            .stack
            .harness
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .expect("the thing is written")
            .written()
            .expect("nothing collides with it");
    }
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;
    let page = |q: &'static str| {
        let (client, cookie) = (client.clone(), cookie.clone());
        async move { read_text(&client, addr, &format!("/ui/search?q={q}"), &cookie).await }
    };

    for thin in ["tractor", "quartz"] {
        let said = page(thin).await;
        assert_eq!(
            said.matches("id=\"search-matching\"").count(),
            1,
            "a thin answer ({thin}) carries the matching note once: {said}"
        );
    }
    let good = page("kiln").await;
    assert_eq!(
        good.matches("href=\"/thing:").count(),
        3,
        "three things are found for the word: {good}"
    );
    assert!(
        !good.contains("search-matching") && !good.contains("search-behind"),
        "a good answer from a loaded index looks as it did: {good}"
    );
    ct.cancel();
}

/// **Hits the page holds and does not list are counted, with the answer's own way to read
/// them.** The seeded board's prose is found by the word `stall`, and the page lists
/// entities and claims only. The words are the shared helper's, so the page and the verb
/// say one thing. Paired with a word that finds only a thing, where no such line shows.
#[tokio::test]
async fn hits_the_page_does_not_list_are_counted_with_the_way_to_read_them() {
    let board = seeded_log_board().await;
    board
        .stack
        .harness
        .writes
        .add_entity(NewEntity::new(
            EntityId("thing:omega".into()),
            "Quartz mortar",
            "fixture",
        ))
        .await
        .expect("the thing is written")
        .written()
        .expect("nothing collides with it");
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let unlisted = read_text(&client, addr, "/ui/search?q=stall", &cookie).await;
    let line = unlisted
        .split_once("id=\"not-listed\">")
        .unwrap_or_else(|| panic!("the unlisted hits are not counted: {unlisted}"))
        .1
        .split_once("</p>")
        .expect("the line closes")
        .0;
    let counted: usize = line
        .split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the line leads with how many: {line}"));
    // The expected count comes from the served verb: every hit it returns that is neither
    // an entity nor a claim is a hit the page cannot list.
    let verb = search_verb_answer(addr, "stall").await;
    let unlisted_by_verb = verb["results"]
        .as_array()
        .unwrap_or_else(|| panic!("the verb lists its hits: {verb}"))
        .iter()
        .filter(|hit| hit["hit"] != "entity" && hit["hit"] != "fact")
        .count();
    assert!(unlisted_by_verb >= 1, "the word finds prose: {verb}");
    assert_eq!(
        counted, unlisted_by_verb,
        "the page counts the hits the verb returns that it does not list: {line}"
    );
    // The way to read them is the verb, by the name the server serves it under:
    // of the words in the line, the ones that are served verbs are the search verb
    // alone, so a line that named another verb, or none, fails.
    let served = served_tools::names(addr).await;
    let verbs_named: Vec<&str> = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| served.iter().any(|tool| tool == word))
        .collect();
    assert_eq!(
        verbs_named,
        ["search"],
        "the line names the verb that returns them, and only it: {line}"
    );

    let listed = read_text(&client, addr, "/ui/search?q=quartz", &cookie).await;
    assert!(
        listed.contains("href=\"/thing:") && !listed.contains("not-listed"),
        "a thing found and nothing held back says nothing about unlisted hits: {listed}"
    );
    ct.cancel();
}

/// **A page that counts hits it does not list never also says nothing was found,
/// and it names only the sources it searched.** The word `prose` is found in the
/// seeded board's prose and in no entity or claim, so the page lists no rows. It
/// says how many it counted and where, and it does not name mail, which this page
/// never searches. Paired with a word nothing holds, which still says nothing was
/// found.
#[tokio::test]
async fn a_page_with_only_unlisted_hits_does_not_say_nothing_found_or_name_mail() {
    let board = seeded_log_board().await;
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let unlisted = read_text(&client, addr, "/ui/search?q=prose", &cookie).await;
    assert!(
        !unlisted.contains("id=\"found\""),
        "the word must find no listed row for this case to be about the empty table: {unlisted}"
    );
    let line = unlisted
        .split_once("id=\"not-listed\">")
        .unwrap_or_else(|| panic!("the unlisted hits are not counted: {unlisted}"))
        .1
        .split_once("</p>")
        .expect("the line closes")
        .0;
    assert!(
        !unlisted.contains("id=\"nothing-found\""),
        "hits counted elsewhere are not nothing: {unlisted}"
    );
    assert!(
        line.contains("prose") && !line.contains("mail"),
        "the line names the source it searched and not the one it did not: {line}"
    );

    let nothing = read_text(&client, addr, "/ui/search?q=zzyzx", &cookie).await;
    assert!(
        nothing.contains("id=\"nothing-found\"") && !nothing.contains("not-listed"),
        "a word nothing holds still says so: {nothing}"
    );
    ct.cancel();
}

async fn searched(words: &str) -> jojobot_query_api::Searched {
    let board = seeded_log_board().await;
    jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    )
    .search(
        &Actor::Operator,
        SearchQuestion {
            words: words.to_string(),
        },
    )
    .await
    .expect("the search is answered")
}

#[tokio::test]
async fn the_handle_answers_a_search_with_the_hit_and_the_loose_matching_note_on_a_thin_answer() {
    let answer = searched("Otto").await;
    assert!(
        answer.hits.iter().any(|hit| matches!(
            hit,
            Hit::Entity { entity, .. }
                if entity.id.as_str() == "bot:otto" && entity.name == "Otto"
        )),
        "the entity named in the words is a hit, under the name the board wrote"
    );
    assert!(
        answer.matching_note.is_some(),
        "a thin answer says the words match loosely"
    );
    assert!(
        answer.index_note.is_none(),
        "a loaded index has no coverage note"
    );
}

/// **A thing seeded through the writes of the log is found by search**: the roster is
/// written after the index opens, so only the follower can have told the index of it.
#[tokio::test]
async fn the_handle_finds_a_thing_the_board_wrote_through_the_log() {
    let answer = searched("Shelbyville").await;
    assert!(
        answer.hits.iter().any(|hit| matches!(
            hit,
            Hit::Entity { entity, .. } if entity.id.as_str() == "place:shelbyville"
        )),
        "the seeded place is a hit: {:?}",
        answer.hits
    );
}
