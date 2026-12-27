//! **A contract: a code goes to a person who is the operator, and to nobody else.**
//!
//! The instance's record names the operator. A code is the operator's word, so a
//! record that names a bot names nobody who can give it.

use serde_json::json;

use super::dsl::Story;

/// "The record names a bot as the operator. Where does a code go?"
///
/// **Nowhere.** The request is refused, no challenge is made and the named bot's
/// box holds no code.
#[tokio::test]
async fn no_code_is_made_when_the_operator_is_not_a_person() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    s.add("bot:marge", "Marge").await;
    s.add("bot:nelson", "Nelson").await;
    s.event_with(
        "topic:instance",
        "who the operator is",
        json!({"operator": "bot:nelson"}),
        &[],
    )
    .await;

    story
        .refused_at_the_door("start_here", json!({"bot": "marge", "ask_for_code": true}))
        .await
        .says("\"wrote\":false");
    s.list("challenge").await.number("/count", 0);
    let mail = story.operators_mail("bot:nelson").await;
    assert!(mail.is_empty(), "no code reached the named bot: {mail:?}");
}
