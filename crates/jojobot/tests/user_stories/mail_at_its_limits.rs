//! "I asked the mail for something it will not do. Did it say so, and leave
//! everything as it was?"
//!
//! Each story here puts a refused call beside the nearest call that lands.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn setup() -> (Story, Session, Session) {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;
    (story, otto, gamma)
}

async fn ask(who: &Session, tool: &str, args: Value) -> Value {
    who.call(tool, args).await.json()
}

#[tokio::test]
async fn a_subject_over_the_cap_is_refused_and_one_at_the_cap_is_delivered() {
    let (_story, otto, gamma) = setup().await;
    let post = |width: usize| json!({"to": "gamma", "subject": "x".repeat(width), "body": "sweep the flue"});

    let over = otto.refusal_body("post_message", post(121)).await;
    assert_eq!(over["status"], "blocked", "{over}");
    let at = ask(&otto, "post_message", post(120)).await;
    assert_ne!(at["status"], "blocked", "{at}");

    let delivery = gamma.drain().await.json();
    assert_eq!(delivery["count"], 1, "{delivery}");
}

#[tokio::test]
async fn an_id_over_the_cap_is_not_answered_as_an_unknown_message() {
    let (_story, _otto, gamma) = setup().await;
    let read = |id: String| json!({ "message_id": id });

    let unknown = gamma
        .refusal_body("read_message", read("abcdefgh23456789".into()))
        .await;
    assert_eq!(unknown["refusal_code"], "UnknownMessage", "{unknown}");
    let too_long = gamma
        .refusal_body("read_message", read("a".repeat(65)))
        .await;
    assert_eq!(too_long["refusal_code"], "InvalidMessage", "{too_long}");
}

#[tokio::test]
async fn closing_an_id_that_cannot_be_one_names_the_id_as_the_fault() {
    let (_story, _otto, gamma) = setup().await;
    let answer = gamma
        .refusal_body("mark_processed", json!({"message_id": "no such id"}))
        .await;
    assert_eq!(answer["refusal_code"], "InvalidMessageId", "{answer}");
}

#[tokio::test]
async fn setting_aside_an_id_that_cannot_be_one_names_the_id_as_the_fault() {
    let (_story, _otto, gamma) = setup().await;
    let answer = gamma
        .refusal_body(
            "mark_processed",
            json!({"message_id": "no such id", "quarantine": "not mine"}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "InvalidMessageId", "{answer}");
}

#[tokio::test]
async fn a_message_already_replaced_is_not_replaced_again() {
    let (_story, otto, gamma) = setup().await;
    let first = otto.post("gamma", "Day", "The fair is on friday.").await;
    let replace = |body: &str| json!({"to": "gamma", "body": body, "supersedes": &first});

    let second = ask(&otto, "post_message", replace("The fair is on sunday.")).await;
    assert_ne!(second["status"], "blocked", "{second}");
    let third = otto
        .refusal_body("post_message", replace("The fair is on monday."))
        .await;
    assert_eq!(third["status"], "blocked", "{third}");

    let delivery = gamma.drain().await;
    delivery.says("on sunday");
    delivery.never_says("on monday");
}

#[tokio::test]
async fn a_reply_that_closes_an_unread_message_does_not_hand_it_back() {
    let (_story, otto, gamma) = setup().await;
    let answered = gamma_receives(&otto, "Which hinge?").await;
    let waiting = gamma_receives(&otto, "Which flue?").await;

    let reply = ask(
        &gamma,
        "post_message",
        json!({"to": "otto", "body": "The left one.", "in_reply_to": &answered}),
    )
    .await;

    // The poster's own waiting mail rides back, less what the reply closed.
    let handed = reply["your_mail"]["messages"].to_string();
    assert!(handed.contains(&waiting), "{reply}");
    assert!(!handed.contains(&answered), "{reply}");
}

async fn gamma_receives(sender: &Session, body: &str) -> String {
    sender.post("gamma", body, body).await
}

#[tokio::test]
async fn notes_that_are_not_one_plain_line_close_nothing() {
    let (_story, otto, gamma) = setup().await;
    let id = otto.post("gamma", "Flue", "sweep the flue").await;
    let close = |notes: &str| json!({"message_id": &id, "notes": notes});

    for notes in ["swept\nand scrubbed", "swept with `soot`", "swept\u{7}"] {
        let answer = gamma.refusal_body("mark_processed", close(notes)).await;
        assert_eq!(
            answer["refusal_code"], "InvalidMessage",
            "{notes:?}: {answer}"
        );
    }
    // Still open, so a plain line is what closes it.
    let closed = gamma.call("mark_processed", close("swept")).await;
    closed.says("swept");
    closed.says("processed");
}

#[tokio::test]
async fn a_reply_to_a_message_nobody_holds_is_not_sent() {
    let (_story, otto, gamma) = setup().await;
    let answer = gamma
        .refusal_body(
            "post_message",
            json!({"to": "otto", "body": "The left one.", "in_reply_to": "abcdefgh23456789"}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "UnknownMessage", "{answer}");

    let delivery = otto.drain().await.json();
    assert_eq!(delivery["count"], 0, "{delivery}");
}

#[tokio::test]
async fn replacing_an_id_that_cannot_be_one_names_the_id_as_the_fault() {
    let (_story, otto, _gamma) = setup().await;
    let answer = otto
        .refusal_body(
            "post_message",
            json!({"to": "gamma", "body": "The left one.", "supersedes": "no such id"}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "InvalidMessageId", "{answer}");
}

#[tokio::test]
async fn notes_that_forge_a_stored_link_close_nothing() {
    let (_story, otto, gamma) = setup().await;
    let id = otto.post("gamma", "Flue", "sweep the flue").await;
    let close = |notes: &str| json!({"message_id": &id, "notes": notes});

    let answer = gamma
        .refusal_body("mark_processed", close("swept by @#k7h2mn"))
        .await;
    assert_eq!(answer["refusal_code"], "InvalidMessage", "{answer}");
    let closed = gamma.call("mark_processed", close("swept")).await;
    closed.says("processed");
}

#[tokio::test]
async fn a_bot_cannot_set_aside_a_message_in_another_bots_box() {
    let (story, otto, gamma) = setup().await;
    otto.add("bot:delta", "Delta").await;
    let id = otto.post("gamma", "Flue", "sweep the flue").await;
    let delta = story.as_bot("bot:delta").await;

    let answer = delta
        .refusal_body(
            "mark_processed",
            json!({"message_id": &id, "quarantine": "not mine"}),
        )
        .await;
    assert_eq!(answer["refusal_code"], "NotYourMessage", "{answer}");

    // Its owner still takes delivery of it.
    gamma.drain().await.says("sweep the flue");
}
