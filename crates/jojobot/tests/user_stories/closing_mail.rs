//! "Close the answered dispatches together; tell my manager if the pile is work."

use serde_json::{Value, json};

use super::dsl::Story;

#[tokio::test]
async fn a_read_mail_pile_teaches_batch_close_and_names_the_manager_once_until_compaction() {
    let (story, gamma) = Story::begin_with_session("bot:gamma").await;
    gamma.add("bot:otto", "Otto").await;
    let otto = story.as_bot("bot:otto").await;
    story
        .as_bot("bot:assistant")
        .await
        .call(
            "capture",
            json!({"subject": "bot:gamma", "content": "reports to Otto",
                   "provenance": "testimony", "sets": {"reports_to": "bot:otto"}}),
        )
        .await;
    for _ in 0..19 {
        otto.post("gamma", "Ledger dispatch", "Check one ledger entry.")
            .await;
    }
    let below = gamma.drain().await.json();
    assert_eq!(below["status_bar"]["mail_pile"], Value::Null, "{below}");
    let twentieth = otto
        .post("gamma", "Last dispatch", "Check the rule too.")
        .await;
    let unread = gamma
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(unread["status_bar"]["mail_pile"], Value::Null, "{unread}");
    let at_twenty = gamma.drain().await.json();
    let pile = &at_twenty["status_bar"]["mail_pile"];
    assert_eq!(pile["read_and_not_closed"], 20, "{at_twenty}");
    let teaching = pile["say"].as_str().expect("the pile gives a next action");
    for name in ["mark_processed", "message_ids", "post_message", "bot:otto"] {
        assert!(teaching.contains(name), "missing {name}: {at_twenty}");
    }
    let once = gamma
        .call("read_mailbox", json!({"counts_only": true}))
        .await
        .json();
    assert_eq!(once["status_bar"]["mail_pile"], Value::Null, "{once}");
    let compacted = gamma
        .call("start_here", json!({"compacted": true, "brief": true}))
        .await
        .json();
    assert_eq!(
        compacted["status_bar"]["mail_pile"]["read_and_not_closed"], 20,
        "{compacted}"
    );
    gamma.processed(&twentieth, "checked the rule").await;
    let below_again = gamma
        .call("start_here", json!({"compacted": true, "brief": true}))
        .await
        .json();
    assert_eq!(
        below_again["status_bar"]["mail_pile"],
        Value::Null,
        "{below_again}"
    );
}
