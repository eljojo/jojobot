//! "I finished several messages at once. What was closed, and what stays?"
//!
//! One call closes many messages with one note. It closes all the open ones or
//! none. A message set aside stays set aside, and a sender who looks at what
//! happened to their message is not given the reader's notes.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn counts(s: &Session) -> Value {
    s.call("read_mailbox", json!({"counts_only": true}))
        .await
        .json()["counts"]
        .clone()
}

async fn read(s: &Session, id: &str) -> Value {
    s.call("read_message", json!({"message_id": id}))
        .await
        .json()
}

async fn history(s: &Session, id: &str) -> Value {
    s.call("read_message", json!({"message_id": id, "history": true}))
        .await
        .json()
}

#[tokio::test]
async fn a_batch_closes_the_open_messages_and_leaves_a_closed_one_as_it_was() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let first = otto.post("gamma", "One", "sweep the flue").await;
    let second = otto.post("gamma", "Two", "oil the hinge").await;
    let third = otto.post("gamma", "Three", "stack the wood").await;

    let gamma = story.as_bot("bot:gamma").await;
    gamma
        .call(
            "mark_processed",
            json!({"message_id": &first, "notes": "swept"}),
        )
        .await;

    // An id sent twice is one message.
    let batch = json!({
        "message_ids": [&first, &second, &third, &second], "notes": "done together",
    });
    let closed = gamma.call("mark_processed", batch.clone()).await.json();
    assert_eq!(closed["processed"], 2, "{closed}");
    assert_eq!(closed["ids"], json!([second, third]), "{closed}");
    assert_eq!(closed["already_processed"], json!([first]), "{closed}");

    assert_eq!(read(&gamma, &first).await["notes"], "swept");
    for id in [&second, &third] {
        let message = read(&gamma, id).await;
        assert_eq!(message["state"], "processed", "{message}");
        assert_eq!(message["notes"], "done together", "{message}");
    }

    // The same call again closes nothing and changes no note.
    let again = gamma.call("mark_processed", batch).await.json();
    assert_eq!(again["processed"], 0, "{again}");
    assert!(
        again.get("delta").is_none(),
        "no note is sent and lost: {again}"
    );
    assert_eq!(read(&gamma, &first).await["notes"], "swept");
}

#[tokio::test]
async fn a_batch_that_is_refused_closes_none_of_its_messages() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    otto.add("bot:delta", "Delta").await;
    let mine = otto.post("gamma", "Mine", "sweep the flue").await;
    let theirs = otto.post("delta", "Theirs", "oil the hinge").await;

    let gamma = story.as_bot("bot:gamma").await;
    let delta = story.as_bot("bot:delta").await;
    let too_many: Vec<String> = (0..201).map(|n| format!("absent{n:010}")).collect();
    for args in [
        json!({"message_ids": [&mine, &theirs]}),
        json!({"message_ids": [&mine, "abcdefgh23456789"]}),
        json!({"message_ids": [&mine], "quarantine": "not real work"}),
        json!({"message_ids": [&mine], "message_id": &mine}),
        json!({"message_ids": []}),
        json!({"message_ids": too_many}),
        json!({}),
    ] {
        gamma
            .refused("mark_processed", args)
            .await
            .says("\"wrote\":false");
        assert_eq!(counts(&gamma).await["new"], 1);
        assert_eq!(counts(&gamma).await["processed"], 0);
        assert_eq!(counts(&delta).await["new"], 1);
    }

    // The positive beside the refusals: the message was there to be closed.
    let closed = gamma
        .call("mark_processed", json!({"message_ids": [&mine]}))
        .await
        .json();
    assert_eq!(closed["processed"], 1, "{closed}");
}

#[tokio::test]
async fn a_message_set_aside_stays_set_aside_and_cannot_be_closed_after_a_restart() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let stray = otto.post("gamma", "Twice", "sweep the flue").await;
    let real = otto.post("gamma", "Once", "oil the hinge").await;

    let gamma = story.as_bot("bot:gamma").await;
    gamma
        .call(
            "mark_processed",
            json!({"message_id": &stray, "quarantine": "posted twice"}),
        )
        .await;

    let restarted = story.restarted().await;
    let gamma = restarted.as_bot("bot:gamma").await;
    for (tool, args) in [
        ("mark_processed", json!({"message_id": &stray})),
        ("mark_processed", json!({"message_ids": [&real, &stray]})),
        ("read_message", json!({"message_id": &stray})),
        (
            "read_message",
            json!({"message_id": &stray, "history": true}),
        ),
    ] {
        gamma.refused(tool, args).await.says("posted twice");
    }
    let held = counts(&gamma).await;
    assert_eq!(held["new"], 1, "{held}");
    assert_eq!(held["processed"], 0, "{held}");

    let delivered = gamma
        .call("read_mailbox", json!({"new_only": false}))
        .await
        .json();
    assert_eq!(delivered["messages"][0]["id"], real.as_str(), "{delivered}");
    assert_eq!(delivered["count"], 1, "{delivered}");
}

#[tokio::test]
async fn the_sender_sees_what_happened_to_a_message_and_not_the_notes() {
    let (story, otto) = Story::begin_with_session("bot:otto").await;
    otto.add("bot:gamma", "Gamma").await;
    let id = otto.post("gamma", "The count", "count the eggs").await;

    let gamma = story.as_bot("bot:gamma").await;
    gamma
        .call(
            "mark_processed",
            json!({"message_id": &id, "notes": "a dozen"}),
        )
        .await;

    // Closed without a read: one change, straight from new.
    let own = history(&gamma, &id).await;
    assert_eq!(own["history"]["count"], 1, "{own}");
    assert_eq!(own["history"]["events"][0]["prior_state"], "new", "{own}");
    assert_eq!(own["history"]["events"][0]["notes"], "a dozen", "{own}");
    assert!(own["history"].get("notes_withheld").is_none(), "{own}");

    let sent = history(&otto, &id).await;
    assert_eq!(sent["state"], "processed", "{sent}");
    assert_eq!(sent["history"]["count"], 1, "{sent}");
    assert_eq!(sent["history"]["notes_withheld"], true, "{sent}");
    assert!(
        sent["history"]["events"][0].get("notes").is_none(),
        "{sent}"
    );
    assert!(!sent.to_string().contains("a dozen"), "{sent}");

    let restarted = story.restarted().await;
    let gamma = restarted.as_bot("bot:gamma").await;
    assert_eq!(history(&gamma, &id).await["history"], own["history"]);
}
