//! "What did that read hand me, and what did it change?"
//!
//! A bot reads its box, or one message by its id. The stories ask what comes
//! back, what is left waiting, and what a restart keeps.

use serde_json::{Value, json};

use super::dsl::{Session, Story};

async fn answer(who: &Session, tool: &str, args: Value) -> Value {
    who.call(tool, args).await.json()
}

/// The message of `answered` that holds `id`, without the mark that says
/// whether an earlier read handed it over.
fn message(answered: &Value, id: &str) -> Value {
    let mut found = answered["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["id"] == id)
        .unwrap_or_else(|| panic!("no message {id}: {answered}"))
        .clone();
    found
        .as_object_mut()
        .expect("a message")
        .remove("seen_before");
    found
}

fn ids(answered: &Value) -> Vec<String> {
    answered["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["id"].as_str().expect("an id").to_string())
        .collect()
}

/// **A delivery hands over the oldest first, and every message reads the same
/// after a restart.** The restarted server still holds them as taken.
#[tokio::test]
async fn a_delivery_reads_the_same_after_a_restart() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;
    let first = s.post("gamma", "Room", "Room four.").await;
    let second = s.post("gamma", "Kiln", "The kiln is cold.").await;

    let delivered = answer(&gamma, "read_mailbox", json!({})).await;
    assert_eq!(
        ids(&delivered),
        [first.clone(), second.clone()],
        "{delivered}"
    );
    for (id, body) in [(&first, "Room four."), (&second, "The kiln is cold.")] {
        let handed = message(&delivered, id);
        assert_eq!(handed["body"], body, "{handed}");
        assert_eq!(handed["state"], "read", "{handed}");
        assert_eq!(handed["sender"], "bot:otto", "{handed}");
    }

    let again = story.restarted().await;
    let gamma = again.session_carried_from(&gamma).await;
    let fresh = answer(&gamma, "read_mailbox", json!({})).await;
    for id in [&first, &second] {
        assert!(!ids(&fresh).contains(id), "it was taken: {fresh}");
    }
    assert_eq!(fresh["leftovers"]["ids"], json!([first, second]), "{fresh}");
    let all = answer(&gamma, "read_mailbox", json!({"new_only": false})).await;
    for id in [&first, &second] {
        assert_eq!(message(&all, id), message(&delivered, id), "{all}");
    }
}

/// **Reading one message by its id takes that one only.** The other stays
/// waiting, and a restart keeps both as they are.
#[tokio::test]
async fn reading_one_message_leaves_the_others_waiting() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    let gamma = story.as_bot("bot:gamma").await;
    let left = s.post("gamma", "Room", "Room four.").await;
    let taken = s.post("gamma", "Kiln", "The kiln is cold.").await;

    let read = answer(&gamma, "read_message", json!({"message_id": &taken})).await;
    assert_eq!(read["body"], "The kiln is cold.", "{read}");
    assert_eq!(read["state"], "read", "{read}");
    assert_eq!(read["seen_before"], false, "{read}");

    let again = story.restarted().await;
    let gamma = again.session_carried_from(&gamma).await;
    let reread = answer(&gamma, "read_message", json!({"message_id": &taken})).await;
    assert_eq!(reread["body"], read["body"], "{reread}");
    assert_eq!(reread["state"], "read", "{reread}");
    assert_eq!(reread["seen_before"], true, "{reread}");

    let delivered = answer(&gamma, "read_mailbox", json!({})).await;
    assert!(ids(&delivered).contains(&left), "{delivered}");
    assert!(!ids(&delivered).contains(&taken), "{delivered}");
    assert_eq!(message(&delivered, &left)["body"], "Room four.");
}

/// **A read that takes nothing writes nothing.** A second read of a taken box,
/// a count with mail waiting, a second read of one message, a read of a
/// finished one and a refused read of another bot's mail leave the log as it
/// was.
#[tokio::test]
async fn a_read_that_takes_nothing_writes_nothing() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("bot:gamma", "Gamma").await;
    s.add("bot:delta", "Delta").await;
    let gamma = story.as_bot("bot:gamma").await;
    let delta = story.as_bot("bot:delta").await;
    let owed = s.post("gamma", "Room", "Room four.").await;
    let finished = s.post("gamma", "Kiln", "The kiln is cold.").await;
    gamma.drain().await;
    gamma.processed(&finished, "lit it").await;

    let written = story.log_events().await;
    let empty = answer(&gamma, "read_mailbox", json!({})).await;
    assert_eq!(ids(&empty), Vec::<String>::new(), "{empty}");
    assert_eq!(story.log_events().await, written, "a second read");

    let waiting = s.post("gamma", "Flue", "The flue is shut.").await;
    let written = story.log_events().await;
    let counted = answer(&gamma, "read_mailbox", json!({"counts_only": true})).await;
    assert_eq!(story.log_events().await, written, "a count");
    assert_eq!(counted["counts"]["new"], 1, "{counted}");
    assert_eq!(counted["counts"]["read"], 1, "{counted}");
    assert_eq!(counted["counts"]["processed"], 1, "{counted}");
    let held = answer(&gamma, "read_message", json!({"message_id": &owed})).await;
    assert_eq!(held["state"], "read", "{held}");
    let done = answer(&gamma, "read_message", json!({"message_id": &finished})).await;
    assert_eq!(done["state"], "processed", "{done}");
    assert_eq!(done["notes"], "lit it", "{done}");
    assert_eq!(done["body"], "The kiln is cold.", "{done}");
    delta
        .refused("read_message", json!({"message_id": &waiting}))
        .await
        .never_says("The flue is shut.");
    assert_eq!(story.log_events().await, written, "reads by id");
}
