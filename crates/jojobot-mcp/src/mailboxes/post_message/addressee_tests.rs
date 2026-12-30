//! **A post to an addressee that has nowhere to receive is refused with the move
//! that works from where the caller stands**: an alias names its bot, a bot with
//! no box is told to boot it, jojobot is told to tell the operator, and a name
//! nothing answers to keeps its old advice.

use crate::harness::with_args;
use crate::harness::*;
use crate::mailboxes::testing::*;
use serde_json::json;

/// **A name that is a bot's alias is refused honestly** — named as an
/// alias, naming the bot it belongs to, and never advised to boot a bot
/// that cannot exist: the box is already open, under a different handle.
#[tokio::test]
async fn posting_to_a_bots_alias_names_the_bot_and_the_address_that_works() {
    let jojobot = mailbox_handler();
    jojobot
        .call(
            "add_entity",
            with_args(
                crate::memory::testing::add_args("bot", "gamma", "gamma"),
                json!({"aliases": ["Dev Two"]}),
            ),
        )
        .await
        .expect("add ok");

    let refused = json_of(
        &jojobot
            .call(
                "post_message",
                json!({"to": "dev-two","sid": as_bot(&jojobot, "otto"),"body": "reporting in"}),
            )
            .await
            .expect("a bad address is an answer, not an error"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false);
    let advice = refused["how_to_proceed"]
        .as_str()
        .expect("advice is a string");
    assert!(
        advice.contains("alias") && advice.contains("bot:gamma"),
        "the refusal has to say this is an alias and name the bot it belongs to: {advice}",
    );
    assert!(
        !advice.contains("start_here"),
        "start_here cannot open a box for a name that was never a bot — the box it means \
         already exists, under a different handle: {advice}",
    );
}

/// **A reply to jojobot is told that nobody reads it and who to tell.** Mail
/// from jojobot is a release note; no bot named jojobot can be booted, so
/// "boot that bot" is a move that does not exist for the caller. The refusal
/// names the operator's handle as the way to reach a person. The paired
/// positive is the bot that exists without a box, which is still told to
/// boot it.
#[tokio::test]
async fn posting_to_jojobot_names_the_operator_and_not_a_boot() {
    let jojobot = mailbox_handler();
    make_box(&jojobot, "otto").await;

    let refused = json_of(
        &jojobot
            .call("post_message", json!({"to": crate::release_notes::SYSTEM_SENDER,"sid": as_bot(&jojobot, "otto"),"body": "thanks"}))
            .await
            .expect("a bad address is an answer, not an error"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false);
    let advice = refused["how_to_proceed"]
        .as_str()
        .expect("advice is a string");
    assert!(
        advice.contains("operator"),
        "the refusal has to name who to tell instead: {advice}",
    );
    assert!(
        !advice.contains("start_here"),
        "no start_here can boot jojobot, so the refusal must not send the caller to one: \
         {advice}",
    );
}

/// **A name nothing answers to is told a move that works.** Booting a name that
/// is no bot opens nothing (the boot answers with the roster), so the refusal
/// must not send the caller to start_here. It names the route that makes a bot
/// and its box, the operator for a person, and the bots that do exist. The
/// paired positive is the bot that exists without a box, still told to boot it.
#[tokio::test]
async fn posting_to_a_name_nothing_answers_to_names_a_move_that_works() {
    let jojobot = mailbox_handler();
    make_box(&jojobot, "otto").await;

    let refused = json_of(
        &jojobot
            .call(
                "post_message",
                json!({"to": "nobody-here","sid": as_bot(&jojobot, "otto"),"body": "reporting in"}),
            )
            .await
            .expect("a bad address is an answer, not an error"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(refused["wrote"], false);
    let advice = refused["how_to_proceed"]
        .as_str()
        .expect("advice is a string");
    assert!(
        !advice.contains("start_here"),
        "booting a name that is no bot opens nothing: {advice}",
    );
    for named in ["add_entity", "operator", "bot:otto"] {
        assert!(
            advice.contains(named),
            "the refusal omits {named}: {advice}"
        );
    }
}

/// **A reply tells a bot nothing about mail of the operator that the bot did not send.** A
/// reply to such a message is refused as a reply to no message is. The bot that sent it may
/// still reply to it.
#[tokio::test]
async fn a_reply_to_another_bots_note_to_the_operator_is_refused_as_an_unknown_id_is() {
    let jojobot = mailbox_handler();
    let writer = owning(&jojobot, "alpha").await;
    let other = owning(&jojobot, "beta").await;
    let person = a_persons_box(&jojobot, "sigma").await;
    let post = |sid: &str, to: &str, answered: Option<&str>| {
        let jojobot = jojobot.clone();
        let args = json!({"to": to, "sid": sid, "body": "the kiln is warm",
            "in_reply_to": answered});
        async move { json_of(&jojobot.call("post_message", args).await.expect("answered")) }
    };
    let note = post(&writer, &person, None).await;
    let id = note["id"].as_str().expect("the note landed").to_string();

    let unknown = post(&other, "alpha", Some("0000000000000000")).await;
    let hidden = post(&other, "alpha", Some(&id)).await;
    assert_eq!(unknown["status"], "blocked", "{unknown}");
    assert_eq!(
        hidden.to_string().replace(&id, "0000000000000000"),
        unknown.to_string(),
    );

    let own = post(&writer, &person, Some(&id)).await;
    assert_eq!(own["in_reply_to"], id.as_str(), "{own}");
}
