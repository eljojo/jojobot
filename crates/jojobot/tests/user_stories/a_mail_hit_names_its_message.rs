//! **A search that finds a message says which message it is.** The hit carries
//! the box, the state, the sender and the id that `read_message` takes, beside
//! the matched words, and leaves the body to the read.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_mail_hit_carries_its_box_state_sender_id_and_snippet() {
    let (_story, s) = Story::begin_with_session("bot:otto").await;
    let id = s
        .post(
            "assistant",
            "the kiln slice",
            "the damper is still hand-cut",
        )
        .await;

    let answer = s
        .call("search", json!({"query": "damper", "include_mail": true}))
        .await
        .json();
    let hit = answer["results"]
        .as_array()
        .and_then(|results| results.iter().find(|hit| hit["hit"] == "message"))
        .unwrap_or_else(|| panic!("the search finds the message: {answer}"));
    assert_eq!(hit["id"], id.as_str(), "the id read_message takes: {hit}");
    assert_eq!(hit["mailbox"], "assistant", "{hit}");
    assert_eq!(hit["state"], "new", "{hit}");
    assert_eq!(hit["sender"], "bot:otto", "{hit}");
    assert!(
        hit["snippet"]
            .as_str()
            .is_some_and(|snippet| snippet.contains("damper")),
        "{hit}"
    );
    assert!(hit["body"].is_null(), "{hit}");
}
