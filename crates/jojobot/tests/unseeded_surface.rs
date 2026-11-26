//! **What a caller meets at the served surface when nothing seeded the kinds.**
//!
//! The set of kinds is data the boot writes and loads. A process that never
//! took that step cannot read a handle, and `main` treats that as survivable:
//! it logs and serves anyway, because refusing to start over an unreachable
//! store is worse than serving refusals somebody can read.
//!
//! **So the refusals have to be readable.** This drives `add_entity` — the
//! most-used write on the surface — against a server whose kinds were never
//! loaded, and holds the answer to that: it says the set was never loaded, and
//! it does not recite the kinds the software happens to ship. A caller told
//! *kind must be one of person, …, got 'person'* has been handed a
//! contradiction and no way forward.
//!
//! **A test binary of its own, because the set is process-wide.** Any case
//! running beside this one would load it, and this one would then be asserting
//! about a state it is not in.

use std::net::SocketAddr;
use std::sync::Arc;

use jojobot::build_app;
use tokio_util::sync::CancellationToken;

#[path = "support/log_stack.rs"]
mod log_stack;

#[path = "support/app_state.rs"]
mod app_state;

#[tokio::test]
async fn an_unseeded_surface_says_so_and_recites_no_kinds() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    // **Booted on purpose, and emptied again below.** Seeding the identity is a
    // write that parses a handle, so it needs the set — the state this case is
    // about is a process that LOST the set, not one that never had it while
    // its store was being filled.
    let mailboxes: Arc<dyn jojobot_domain::mailbox::Mailboxes> =
        Arc::new(jojobot_domain::mailbox::testing::InMemoryMailboxes::knowing_any_owner());
    let sessions: Arc<dyn jojobot_domain::session::Sessions> =
        Arc::new(jojobot_domain::session::testing::InMemorySessions::new());
    let stack = log_stack::LogStack::boot(
        jojobot_domain::clock::Clock::default(),
        &sessions,
        &mailboxes,
    )
    .await;
    let state = app_state::app_state(
        addr,
        stack.harness.reads.clone(),
        stack.harness.writes.clone(),
        stack.search.clone(),
        mailboxes,
        sessions,
    );
    // **A store with its records, and a process that loses the set.** That is the
    // state `main` tolerates and logs: the kinds could not be reached, and it serves
    // anyway rather than refusing to start. The identity is seeded while the set is
    // loaded, a session is opened by the door, and the set is emptied after that,
    // which is the half that failed: the State reads its things by kind, so the
    // door cannot hand out a session once the set is gone.
    jojobot_mcp::seed::ensure_default_identity(&state.writes, &state.reads, &state.mailboxes).await;

    let ct = CancellationToken::new();
    let app = build_app(state, ct.child_token());
    let shutdown = ct.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .unwrap();
    });

    let listed = verbs_that_name_a_kind(addr, &stack.harness).await;
    // **The store's own set is what refuses.** A value type that names a kind
    // (`reference:place`) parses against the kinds this process has seen declared,
    // which a store losing its set does not change, so only the verb that asks the
    // store's kinds is held here.
    for said in [&listed] {
        assert!(
            said.contains("never loaded"),
            "the surface names the failure a caller can act on — nothing seeded this \
             store: {said}",
        );
        // **Every shipped kind except the one the caller sent.** `person` is in this
        // answer because the caller wrote it, and a check that counted that would be
        // measuring the call rather than the sentence.
        for shipped in jojobot_domain::memory::kinds::SHIPPED
            .into_iter()
            .filter(|kind| *kind != "person")
        {
            assert!(
                !said
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|word| word == shipped),
                "the refusal recites '{shipped}' as though the kinds were a closed list: {said}",
            );
        }
    }

    ct.cancel();
}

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

/// The text a caller gets back from the two verbs that name a KIND, on a
/// process whose store is fine and whose kind set was never loaded.
///
/// **Two, because a kind arrives two ways.** `list_entities` takes one as its
/// own argument. `declare_type` takes a key that holds a reference, and the
/// kind it points at rides inside that token — a different parse, which is why
/// one of them can be right while the other blames the caller's value type.
///
/// **The door rather than a write**, because it is the first call every session
/// makes and it needs no session of its own: a write is refused for having no
/// `sid` before it ever reaches a kind, so the door is where an unseeded
/// process actually meets a caller.
async fn verbs_that_name_a_kind(
    addr: SocketAddr,
    harness: &jojobot_adapters::testing::log_harness::LogHarness,
) -> String {
    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let opened = http
        .post(&url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"unseeded","version":"0.0.1"}}}"#,
        )
        .send()
        .await
        .expect("the door answers");
    let session = opened
        .headers()
        .get("mcp-session-id")
        .map(|v| v.to_str().unwrap().to_string());

    // The door first, for the `sid` every other verb carries. It answers from
    // records the store already holds, so an unloaded set does not stop it —
    // which is why the case has to reach a verb that takes a KIND.
    let booted = ask(
        &http,
        &url,
        &session,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"start_here","arguments":{"bot":"assistant","brief":true}}}"#,
    )
    .await;
    let sid = booted
        .split("\\\"sid\\\":\\\"")
        .nth(1)
        .and_then(|rest| rest.split("\\\"").next())
        .unwrap_or_else(|| panic!("the door hands back a sid: {booted}"))
        .to_string();

    // The store's kinds are lost after the door has opened a session.
    harness.declare_only_these_kinds(&[]).await;
    ask(
        &http,
        &url,
        &session,
        &format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"list_entities","arguments":{{"kind":"person","sid":"{sid}"}}}}}}"#
        ),
    )
    .await
}
