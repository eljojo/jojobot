//! "What can I find, and what can somebody else find of mine?"
//!
//! A search reads mail and runs as well as memory, and it shows each caller only
//! what that caller may read. It takes no delivery of the mail it finds.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

/// Send `body` to `to`, and answer with the message's id.
async fn post(sender: &Session, to: &str, body: &str) -> String {
    let sent = sender
        .call("post_message", json!({"to": to, "body": body}))
        .await;
    sent.json()["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a post answers with its id: {}", sent.raw()))
        .to_string()
}

/// The values under `key` of every hit of one kind, sorted.
fn under(found: &Value, kind: &str, key: &str) -> Vec<String> {
    let mut values: Vec<String> = found["results"]
        .as_array()
        .unwrap_or_else(|| panic!("a search answers with results: {found}"))
        .iter()
        .filter(|hit| hit["hit"] == kind)
        .map(|hit| hit[key].as_str().unwrap_or_default().to_string())
        .collect();
    values.sort();
    values
}

/// The ids of the messages `who` finds under `query`, mail asked for.
async fn mail_found(who: &Session, query: &str) -> Vec<String> {
    let found = who
        .call("search", json!({"query": query, "include_mail": true}))
        .await;
    under(&found.json(), "message", "id")
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[tokio::test]
async fn a_message_to_the_operator_is_found_by_nobody() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("person:milhouse", "Milhouse").await;
    otto.call(
        "capture",
        json!({"subject": "topic:instance", "content": "who the operator is",
               "sets": {"operator": "person:milhouse"}}),
    )
    .await;
    story.permit_operator_posts("bot:otto").await;
    post(&otto, "person:milhouse", "the kiln is cold").await;
    let assistant = story.as_bot("bot:assistant").await;
    otto.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;

    for (who, session) in [
        ("the sender", &otto),
        ("the assistant", &assistant),
        ("another bot", &omega),
    ] {
        assert_eq!(
            mail_found(session, "kiln").await,
            Vec::<String>::new(),
            "{who}"
        );
    }
}

#[tokio::test]
async fn a_bot_finds_its_own_sent_mail_and_nobody_elses_above_or_beside_it() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:omega", "Omega").await;
    otto.add("bot:sigma", "Sigma").await;
    otto.add("bot:gamma", "Gamma").await;
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call(
            "capture",
            super::chart::reporting_to("bot:sigma", "bot:omega"),
        )
        .await;
    let sigma = story.as_bot("bot:sigma").await;

    // Omega is above sigma. Gamma is beside it.
    let up = post(&sigma, "bot:omega", "kiln report going up").await;
    let across = post(&sigma, "bot:gamma", "kiln report going across").await;
    post(&otto, "bot:omega", "kiln order from otto to omega").await;
    post(&otto, "bot:gamma", "kiln order from otto to gamma").await;

    assert_eq!(mail_found(&sigma, "kiln").await, sorted(vec![up, across]));
}

#[tokio::test]
async fn a_call_without_a_sid_finds_no_mail_and_no_run() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:omega", "Omega").await;
    post(&otto, "bot:omega", "the kiln is cold").await;
    otto.call("journal", json!({"entry": "looked at the kiln"}))
        .await;
    otto.fact("bot:omega", "keeps the kiln").await;

    let (found, _) = story
        .call("search", json!({"query": "kiln", "include_mail": true}))
        .await;
    let found = found.json();
    assert_eq!(
        under(&found, "message", "id"),
        Vec::<String>::new(),
        "{found}"
    );
    assert_eq!(
        under(&found, "session", "session"),
        Vec::<String>::new(),
        "{found}"
    );
    // The search did run: the claim is there.
    assert_eq!(
        under(&found, "fact", "content"),
        ["keeps the kiln"],
        "{found}"
    );
}

#[tokio::test]
async fn mail_is_found_only_when_asked_for_and_never_beside_a_claim_or_kind_filter() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;
    let sent = post(&otto, "bot:omega", "the kiln is cold").await;

    let unasked = omega.call("search", json!({"query": "kiln"})).await;
    assert_eq!(
        under(&unasked.json(), "message", "id"),
        Vec::<String>::new(),
        "{}",
        unasked.raw()
    );
    assert_eq!(mail_found(&omega, "kiln").await, [sent]);

    for filter in [
        json!({"kind": "bot"}),
        json!({"status": "active"}),
        json!({"subject": "bot:omega"}),
    ] {
        let mut args = json!({"query": "kiln", "include_mail": true});
        for (key, value) in filter.as_object().expect("a filter is an object") {
            args[key] = value.clone();
        }
        let found = omega.call("search", args).await;
        assert_eq!(
            under(&found.json(), "message", "id"),
            Vec::<String>::new(),
            "{filter}: {}",
            found.raw()
        );
    }
}

#[tokio::test]
async fn a_bot_finds_its_own_past_run_and_never_another_bots() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;
    omega
        .call("journal", json!({"entry": "fired the kiln for omega"}))
        .await;
    omega.wrap("done").await;
    otto.call("journal", json!({"entry": "swept the kiln for otto"}))
        .await;
    otto.wrap("done").await;

    let later = story.as_bot("bot:omega").await;
    let found = later.call("search", json!({"query": "kiln"})).await;
    // One hit for each passage of the run that holds the word.
    let mut runs = under(&found.json(), "session", "bot");
    runs.dedup();
    assert_eq!(runs, ["bot:omega"], "{}", found.raw());
    found.says("for omega").never_says("for otto");
}

#[tokio::test]
async fn a_search_that_finds_a_message_does_not_take_delivery_of_it() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:omega", "Omega").await;
    let omega = story.as_bot("bot:omega").await;
    let sent = post(&otto, "bot:omega", "the kiln is cold").await;

    assert_eq!(mail_found(&omega, "kiln").await, [sent]);

    let waiting = omega
        .call("read_mailbox", json!({"counts_only": true}))
        .await;
    assert_eq!(waiting.json()["counts"]["new"], 1, "{}", waiting.raw());
}
