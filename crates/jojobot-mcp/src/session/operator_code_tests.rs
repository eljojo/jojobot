//! **A code goes to the operator, who is a person.** A record written before the
//! instance's record had to name a person can hold a bot, and no verb writes one
//! now. These cases plant that record past the write guard.

use jojobot_domain::memory::EntityId;

use crate::Jojobot;
use crate::harness::{Served, handler_staged, json_of, make_bot};
use crate::memory::testing::ensure;

async fn asked(jojobot: &Jojobot, bot: &str) -> serde_json::Value {
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    json_of(
        &jojobot
            .ask_for_code(&EntityId(format!("bot:{bot}")), today)
            .await
            .expect("an ask is answered"),
    )
}

async fn letters(jojobot: &Jojobot) -> usize {
    jojobot
        .mailboxes
        .scan_messages()
        .await
        .expect("the mail reads")
        .len()
}

async fn names_as_operator(jojobot: &Jojobot, served: &Served, handle: &str) {
    ensure(jojobot, "topic:instance").await;
    served.fields_past_the_guard("topic:instance", &[("operator", handle)]);
}

/// A record that names a person gets the letter. A record that names a bot gets
/// a refusal, and no letter is written.
#[tokio::test]
async fn no_code_is_made_when_the_record_names_a_bot_as_operator() {
    let (jojobot, served) = handler_staged();
    for bot in ["marge", "nelson", "gamma"] {
        make_bot(&jojobot, bot).await;
    }
    ensure(&jojobot, "person:lisa").await;

    names_as_operator(&jojobot, &served, "person:lisa").await;
    let made = asked(&jojobot, "marge").await;
    assert!(made["challenge"]["handle"].is_string(), "{made}");
    assert_eq!(letters(&jojobot).await, 1, "the person was written to");

    names_as_operator(&jojobot, &served, "bot:gamma").await;
    let refused = asked(&jojobot, "nelson").await;
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false, "{refused}");
    assert_eq!(letters(&jojobot).await, 1, "no letter for the bot");
}
