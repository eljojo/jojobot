use crate::served_tools;
use crate::support::ui_board::*;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::build_new_fact;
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

/// **Hits past the page's size are counted too.** The page asks for no size, so the
/// answer holds the first few of everything found. Seven claims say one word. The
/// expected count is the verb's own total less the rows on the page.
#[tokio::test]
async fn hits_past_the_size_of_the_page_are_counted() {
    let board = seeded_log_board().await;
    let writes = &board.stack.harness.writes;
    for day in 1..=7 {
        writes
            .capture(build_new_fact(
                EntityId("person:alpha".into()),
                format!("saw the ocelot on day {day}"),
                jiff::civil::date(2026, 9, day),
            ))
            .await
            .expect("the claim is written")
            .written()
            .expect("nothing collides with it");
    }
    let (addr, ct, client, cookie) = signed_in_over_the_log(&board).await;

    let page = read_text(&client, addr, "/ui/search?q=ocelot", &cookie).await;
    let listed = page.matches("saw the ocelot").count();
    let line = page
        .split_once("id=\"not-listed\">")
        .unwrap_or_else(|| panic!("the hits past the page's size are not counted: {page}"))
        .1
        .split_once("</p>")
        .expect("the line closes")
        .0;
    let counted: usize = line
        .split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the line leads with how many: {line}"));
    let verb = search_verb_answer(addr, "ocelot").await;
    let total = verb["total"]
        .as_u64()
        .unwrap_or_else(|| panic!("the verb says how many there are: {verb}"));
    assert_eq!(total, 7, "the word finds the seven claims: {verb}");
    assert_eq!(
        counted,
        total as usize - listed,
        "every hit is on the page or counted: {line}"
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

/// The page a search from the box comes to.
async fn searched(words: &str) -> String {
    let (addr, ct, client, cookie) = signed_in().await;
    let page = read_text(&client, addr, &format!("/ui/search?q={words}"), &cookie).await;
    ct.cancel();
    page
}

#[tokio::test]
async fn a_thin_answer_lists_the_thing_named_and_says_the_words_match_loosely() {
    let page = searched("Otto").await;
    assert!(
        page.contains("href=\"/bot:otto/\"") && page.contains("<td>Otto</td>"),
        "the entity named in the words is a hit, under the name the board wrote: {page}"
    );
    assert!(
        page.contains("id=\"search-matching\""),
        "a thin answer says the words match loosely: {page}"
    );
    assert!(
        !page.contains("id=\"search-behind\""),
        "a loaded index has no coverage note: {page}"
    );
}

/// **A thing seeded through the writes of the log is found by search**: the roster is
/// written after the index opens, so only the follower can have told the index of it.
#[tokio::test]
async fn a_search_from_the_box_finds_a_thing_the_board_wrote_through_the_log() {
    let page = searched("Shelbyville").await;
    assert!(
        page.contains("place:shelbyville"),
        "the seeded place is a hit: {page}"
    );
}
