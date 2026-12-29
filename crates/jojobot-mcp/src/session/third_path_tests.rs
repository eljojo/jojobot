//! Cases for the third path: one run, from its start to its wrap.

use jojobot_domain::memory::EntityId;
use serde_json::json;

use crate::harness::*;
use crate::memory::testing::ensure;
use crate::*;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 1, 1)
}

/// Whether a code reached any box, and whether the answer names a challenge.
async fn code_left(jojobot: &Jojobot) -> (bool, String) {
    let answer = jojobot
        .ask_for_code(&EntityId("bot:gamma".into()), day())
        .await
        .expect("ask answers");
    let body = json_of(&answer);
    let mail = crate::mailboxes::testing::mail_of(jojobot).all();
    let sent = mail.iter().any(|message| message.body.contains("Code: "));
    let made = body["challenge"]["handle"].is_string();
    (sent || made, body.to_string())
}

#[tokio::test]
async fn k1_an_operator_record_that_names_a_bot_gets_no_code() {
    let (jojobot, served) = handler_staged();
    for thing in ["bot:gamma", "bot:otto", "topic:instance"] {
        ensure(&jojobot, thing).await;
    }
    served.fields_past_the_guard("topic:instance", &[("operator", "bot:otto")]);

    let (left, answer) = code_left(&jojobot).await;
    assert!(!left, "{answer}");
}

/// One call through the dispatch, which is where a request id is kept.
async fn dispatched(server: &Jojobot, verb: &str, args: serde_json::Value) -> serde_json::Value {
    use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
    let request = serde_json::from_value(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": verb, "arguments": args}
    }))
    .expect("a request");
    let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
    let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
    let reply = replies.recv().await.expect("a reply");
    let reply = serde_json::to_value(reply).expect("a reply as JSON");
    running.cancel().await.expect("the server stops");
    let text = reply["result"]["content"][0]["text"].as_str();
    let text = text.unwrap_or_else(|| panic!("a tool body: {reply}"));
    serde_json::from_str(text).expect("a JSON body")
}

#[tokio::test]
async fn k3_a_start_sent_again_under_its_request_id_hands_out_no_stored_key() {
    let (jojobot, _) = handler_staged();
    ensure(&jojobot, "bot:gamma").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let start = json!({"bot": "gamma", "resume": "new", "sid": sid, "request_id": "alpha"});
    let mut keys = Vec::new();
    for _ in 0..2 {
        let body = dispatched(&jojobot, "start_here", start.clone()).await;
        keys.push(body["session"]["sid"].as_str().map(str::to_string));
        assert!(keys.last().is_some_and(Option::is_some), "{body}");
    }
    assert_ne!(keys[0], keys[1]);
}

#[tokio::test]
async fn k4_a_code_asked_again_under_one_request_id_is_told_the_first_still_stands() {
    let (jojobot, _) = handler_staged();
    ensure(&jojobot, "bot:gamma").await;
    crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let ask = json!({"bot": "gamma", "ask_for_code": true, "sid": sid, "request_id": "sigma"});
    let first = dispatched(&jojobot, "start_here", ask.clone()).await;
    assert!(first["challenge"]["handle"].is_string(), "{first}");
    let again = dispatched(&jojobot, "start_here", ask).await;
    assert_eq!(again["status"], "blocked", "{again}");
}

#[tokio::test]
async fn k5_another_run_reusing_the_request_id_of_a_start_writes_its_own_entry() {
    let (jojobot, _) = handler_staged();
    ensure(&jojobot, "bot:gamma").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let start = json!({"bot": "gamma", "resume": "new", "sid": sid, "request_id": "1"});
    let started = dispatched(&jojobot, "start_here", start).await;
    assert!(started["session"]["sid"].is_string(), "{started}");
    let entry = json!({"entry": "sigma", "sid": sid, "request_id": "1"});
    let answer = dispatched(&jojobot, "journal", entry).await;
    assert!(answer["session"]["sid"].is_null(), "{answer}");
    assert_ne!(answer["status"], "blocked", "{answer}");
}
