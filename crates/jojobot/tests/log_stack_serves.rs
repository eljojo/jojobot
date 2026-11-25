//! **A server over the log alone serves what it writes.** The reads, the writes and the search
//! index of one `LogHarness` stand behind the HTTP surface; a thing created through the
//! `add_entity` verb is read back through `list_entities` and found by `search`, and none of it
//! went through a memory port. The search here is the production one, which reads the State again
//! on each query, so this case does not pin the follower: the adapters' harness case that
//! searches with no refresh of its own does.

use std::net::SocketAddr;
use std::sync::Arc;

use jojobot::build_app;
use jojobot_domain::clock::Clock;
use jojobot_domain::mailbox::Mailboxes;
use jojobot_domain::memory::testing::InMemoryMemory;
use jojobot_domain::session::Sessions;
use tokio_util::sync::CancellationToken;

#[path = "support/log_stack.rs"]
mod log_stack;

/// One tools/call, answered as text.
async fn ask(http: &reqwest::Client, url: &str, session: &Option<String>, body: &str) -> String {
    let mut asking = http
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string());
    if let Some(session) = session {
        asking = asking.header("mcp-session-id", session.clone());
    }
    let answered = asking
        .send()
        .await
        .expect("the verb answers")
        .text()
        .await
        .expect("a body");
    answered
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .find(|json| serde_json::from_str::<serde_json::Value>(json).is_ok())
        .unwrap_or_else(|| panic!("one JSON-RPC message: {answered}"))
        .to_string()
}

fn body_of(answer: &str) -> serde_json::Value {
    let message: serde_json::Value = serde_json::from_str(answer).expect("a JSON-RPC message");
    let text = message["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("an answer with a body: {message}"));
    serde_json::from_str(text).expect("the answer is JSON")
}

async fn call(
    http: &reqwest::Client,
    url: &str,
    session: &Option<String>,
    id: u32,
    tool: &str,
    arguments: &str,
) -> serde_json::Value {
    body_of(
        &ask(
            http,
            url,
            session,
            &format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
            ),
        )
        .await,
    )
}

#[tokio::test]
async fn a_server_over_the_log_serves_what_it_writes_and_search_finds_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let sessions: Arc<dyn Sessions> =
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new());
    let mailboxes: Arc<dyn Mailboxes> =
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner());
    let stack = log_stack::LogStack::boot(Clock::Real, &sessions, &mailboxes).await;
    let state = stack.app_state(
        addr,
        Arc::new(InMemoryMemory::booted()),
        mailboxes,
        sessions,
        Clock::Real,
    );
    let ct = CancellationToken::new();
    let app = build_app(state, ct.child_token());
    let shutdown = ct.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .unwrap();
    });

    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let opened = http
        .post(&url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"log-stack","version":"0.0.1"}}}"#,
        )
        .send()
        .await
        .expect("the door answers");
    let session = opened
        .headers()
        .get("mcp-session-id")
        .map(|v| v.to_str().unwrap().to_string());
    let door = call(
        &http,
        &url,
        &session,
        2,
        "start_here",
        r#"{"bot":"assistant","brief":true}"#,
    )
    .await;
    let sid = door["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the door hands back a sid: {door}"))
        .to_string();

    let added = call(
        &http,
        &url,
        &session,
        3,
        "add_entity",
        &format!(
            r#"{{"kind":"thing","handle":"thing:red-bike","name":"Red Bike","source":"user-named","sid":"{sid}"}}"#
        ),
    )
    .await;
    assert_ne!(added["status"], "blocked", "the thing is created: {added}");

    let listed = call(
        &http,
        &url,
        &session,
        4,
        "list_entities",
        &format!(r#"{{"kind":"thing","sid":"{sid}"}}"#),
    )
    .await;
    assert!(
        listed.to_string().contains("thing:red-bike"),
        "the thing is read back from the State the write landed in: {listed}"
    );

    let mut found = serde_json::Value::Null;
    for turn in 0..50 {
        found = call(
            &http,
            &url,
            &session,
            10 + turn,
            "search",
            &format!(r#"{{"query":"Bike","sid":"{sid}"}}"#),
        )
        .await;
        if found.to_string().contains("thing:red-bike") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        found.to_string().contains("thing:red-bike"),
        "search finds what the log path wrote: {found}"
    );

    ct.cancel();
}
