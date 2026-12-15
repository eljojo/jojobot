//! "Ralph's assistant keeps adding thoughts to the moving thread, and the
//! thread only holds three. Can it raise the limit itself?"
//!
//! A thread is bounded on purpose, and the bots that write thoughts into it are
//! the ones the bound is for. **A bot that writes into a thread never changes its
//! ceiling; a bot above one of them on the chart does; a bot on another chart does
//! not.** Taking the ceiling off follows the same rule. A thread nobody has written
//! into binds nobody yet, so any bot sets its first ceiling.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn a_threads_ceiling_is_raised_by_a_bot_above_its_writers_and_never_by_them() {
    let story = Story::begin("bot:otto").await;
    let s = story.session().await.asking_whole();
    s.add("thread:milhouse-moves", "Milhouse moves").await;
    for bot in ["marge", "patty", "nelson", "moe", "ralph"] {
        s.add(&format!("bot:{bot}"), bot).await;
    }
    let patty = story.as_bot("bot:patty").await;
    let nelson = story.as_bot("bot:nelson").await;
    let ralph = story.as_bot("bot:ralph").await;
    let reports_to = |bot: &str, manager: &str| {
        json!({
            "subject": bot, "content": format!("{bot} reports up"),
            "provenance": "testimony", "sets": {"reports_to": manager},
        })
    };

    // Two charts: ralph reports to patty, patty to marge; nelson to moe.
    let assistant = story.as_bot("bot:assistant").await;
    assistant
        .call("capture", reports_to("bot:patty", "bot:marge"))
        .await;
    assistant
        .call("capture", reports_to("bot:ralph", "bot:patty"))
        .await;
    assistant
        .call("capture", reports_to("bot:nelson", "bot:moe"))
        .await;

    // ── nobody has written into the thread: any bot sets its first ceiling ──
    let address = nelson
        .call(
            "capture",
            json!({
                "subject": "thread:milhouse-moves", "content": "how much the move holds",
                "sets": {"thought_capacity": "3"},
            }),
        )
        .await
        .field("address");
    s.call("recall", json!({"subject": "thread:milhouse-moves"}))
        .await
        .says("\"thought_capacity\":\"3\"");

    // ── ralph writes a thought into the thread ──────────────────────────────
    ralph
        .call(
            "capture",
            json!({
                "subject": "bot:ralph", "content": "the move is still on",
                "shape": "connection", "object": "thread:milhouse-moves",
            }),
        )
        .await;
    let raise = |value: &str| json!({"address": address, "sets": {"thought_capacity": value}});

    // ── ralph never raises it, and the refusal names the bots that may ──────
    ralph
        .refused("update_fact", raise("50"))
        .await
        .says("thought_capacity")
        .says("bot:patty")
        .says("bot:marge")
        .says("\"wrote\":false");
    ralph
        .refused(
            "capture",
            json!({
                "subject": "thread:milhouse-moves", "content": "a larger ceiling",
                "sets": {"thought_capacity": "50"},
            }),
        )
        .await
        .says("bot:patty");
    // ── nor does a bot on another chart, which the same write from patty shows
    //    is not about the write ───────────────────────────────────────────────
    nelson
        .refused("update_fact", raise("50"))
        .await
        .says("bot:patty")
        .says("\"wrote\":false");
    s.call("recall", json!({"subject": "thread:milhouse-moves"}))
        .await
        .says("\"thought_capacity\":\"3\"");

    // ── patty, ralph's manager, raises it, and the head above patty does too ──
    patty.call("update_fact", raise("5")).await;
    s.call("recall", json!({"subject": "thread:milhouse-moves"}))
        .await
        .says("\"thought_capacity\":\"5\"");
}
