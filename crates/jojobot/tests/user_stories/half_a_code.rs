//! "I have the reference and not the code yet. Does trying cost me anything?"
//!
//! A code is presented with both halves, and it is asked for on a call of its
//! own. A call that gets that wrong boots nothing, counts no wrong try and
//! spends nothing, so the code the operator typed still works.

use serde_json::json;

use super::chain_of_trust::{an_instance_with_an_operator, ask_and_read};
use super::dsl::Story;

#[tokio::test]
async fn half_a_code_counts_no_try_and_the_whole_code_still_boots() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    an_instance_with_an_operator(&s).await;
    let (challenge, code) = ask_and_read(&story, "marge").await;
    let mails = story.operators_mail("person:lisa").await.len();

    for args in [
        json!({"bot": "marge", "challenge": challenge}),
        json!({"bot": "marge", "code": code}),
        json!({"bot": "marge", "ask_for_code": true, "challenge": challenge, "code": code}),
        json!({"challenge": challenge, "code": code}),
    ] {
        story
            .refused_at_the_door("start_here", args)
            .await
            .never_says(&code);
    }

    s.call("recall", json!({"subject": challenge}))
        .await
        .says("\"state\":\"issued\"")
        .says("\"wrong_tries\":\"0\"");
    s.list("voucher").await.number("/count", 0);
    assert_eq!(story.operators_mail("person:lisa").await.len(), mails);

    let (_, booted) = story
        .call(
            "start_here",
            json!({"bot": "marge", "challenge": challenge, "code": code}),
        )
        .await;
    assert!(booted.is_some(), "the whole code boots");
    s.list("voucher").await.number("/count", 1);
}
