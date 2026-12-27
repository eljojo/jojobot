//! "It refused me. Is it worth trying again, or is something else needed?"
//!
//! **Every refusal says who fixes it, in a word read before the prose.** `retry`
//! means the same call may succeed later; `change` means the call itself has to
//! change, and the refusal names what; `person` means damage or a decision only
//! a person can make, where sending the call again will not help. An agent that
//! met a refusal and had to read a paragraph to learn whether to try again would
//! try again, so the word comes first.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_refusal_says_whether_a_person_is_needed_before_anything_is_retried() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:sigma", "Sigma").await;
    let sigma = story.as_bot("bot:sigma").await;

    // ── the positive: an ordinary read is no refusal and carries no word ────
    sigma.drain().await.never_says("fix_by");

    // ── damage: a message nobody can read. The first answer names the person ─
    story.mail_is_unreadable_in("bot:sigma", "4212").await;
    let met = sigma
        .refused("read_message", json!({"message_id": "4212"}))
        .await;
    assert_eq!(met.json()["fix_by"], "person", "{}", met.raw());
    let raw = met.raw();
    // `None` sorts before `Some`, so an absent needle would pass an order check.
    let at = |needle: &str| {
        raw.find(needle)
            .unwrap_or_else(|| panic!("the refusal does not hold {needle}: {raw}"))
    };
    assert!(
        at("\"fix_by\"") < at("\"how_to_proceed\""),
        "the word is read before the prose: {raw}"
    );
    // Trying again changes nothing, which is what the word said.
    let again = sigma
        .refused("read_message", json!({"message_id": "4212"}))
        .await;
    assert_eq!(again.json()["fix_by"], "person", "{}", again.raw());

    // ── a mistake in the call: the word says the call has to change ─────────
    let mistaken = s
        .refused("read_message", json!({"message_id": "no-such-message"}))
        .await;
    assert_eq!(mistaken.json()["fix_by"], "change", "{}", mistaken.raw());
    mistaken.never_says("\"fix_by\":\"person\"");

    s.wrap("met a refusal that needed a person and one that needed a change")
        .await;
}
