//! **A write the binary serves goes through the log path, and reads back.** The binary
//! hands one handle over the writer's own ledgers to every call: a thing added, a claim
//! captured that names another thing, and a claim edited, each decided over the claims
//! State in the writer's queue. A binary that wired no log would send these to the store's
//! own bodies and this case would still read the same words, so it also reads the stored
//! claim out of the event log: the mention is stored as the mark the other thing wears
//! and never as the spelling the caller typed.

use std::process::Stdio;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_exercise::surface::Surface;
use serde_json::json;

#[tokio::test]
async fn a_claim_that_names_a_thing_is_decided_over_the_state_and_reads_back() {
    let scratch = Scratch::new("binary-serves-a-log-path-write");
    let http_port = free_port();
    let store_port = free_port();

    let binary = jojobot_exercise::room::server_binary().expect("the built jojobot binary");
    let mut child = tokio::process::Command::new(binary)
        .env("STATE_DIRECTORY", &scratch.0)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", format!("127.0.0.1:{http_port}"))
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let _serving = wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the binary {failure}"));
    let surface = Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
        .await
        .expect("connecting to the binary");
    let started = surface
        .must("start_here", json!({"bot": "assistant", "brief": true}))
        .await
        .expect("the shipped assistant boots");
    let sid = started["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the boot hands back a session: {started}"));

    // **The passes that ran on this fresh store wrote through the log path**: the shipped
    // identity the boot above used and the instance record are there to read.
    for seeded in ["bot:assistant", "topic:instance"] {
        let read = surface
            .must("recall", json!({"subject": seeded, "sid": sid}))
            .await
            .unwrap_or_else(|why| panic!("{seeded} reads after the startup passes: {why}"));
        assert!(
            read.to_string().contains(seeded),
            "the startup pass wrote {seeded}: {read}"
        );
    }

    for (handle, name) in [("ned-flanders", "Ned Flanders"), ("maude", "Maude")] {
        surface
            .must(
                "add_entity",
                json!({"kind": "person", "handle": handle, "name": name,
                       "source": "user-named", "sid": sid}),
            )
            .await
            .expect("the thing is added");
    }
    surface
        .must(
            "capture",
            json!({"subject": "person:ned-flanders",
                   "content": "Married to @person:maude.",
                   "provenance": "testimony", "sid": sid}),
        )
        .await
        .expect("the claim lands");

    let recalled = surface
        .must(
            "recall",
            json!({"subject": "person:ned-flanders", "facts": true, "sid": sid}),
        )
        .await
        .expect("the thing reads back");
    assert!(
        recalled.to_string().contains("Married to @person:maude."),
        "the claim reads back with the handle the caller typed: {recalled}"
    );

    // **Search follows a write of the log path**: the claim just written is found by one of
    // its words, which only the index's re-read of the touched thing can have given it.
    let found = surface
        .must("search", json!({"query": "Married", "sid": sid}))
        .await
        .expect("search answers");
    assert!(
        found.to_string().contains("ned-flanders"),
        "search finds the claim a log-path write made: {found}"
    );

    let live = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_lazy(&format!("mysql://root@127.0.0.1:{store_port}/jojobot"))
        .expect("a pool on the binary's store");
    let payloads: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT payload FROM event_log WHERE slot LIKE 'b:%'")
            .fetch_all(&live)
            .await
            .expect("the event log reads");
    let stored: Vec<String> = payloads
        .iter()
        .flat_map(|payload| jojobot_adapters::testing::stored_members(payload))
        .filter_map(|bytes| String::from_utf8(bytes).ok())
        .filter(|event| event.contains("Married to"))
        .collect();
    live.close().await;
    surface.finish().await;
    child.start_kill().expect("the binary stops");
    child.wait().await.expect("the binary is reaped");
    assert_eq!(stored.len(), 1, "the claim is in the log once: {stored:?}");
    assert!(
        !stored[0].contains("@person:maude"),
        "the log holds the mark the thing wears, not the spelling: {}",
        stored[0]
    );
}
