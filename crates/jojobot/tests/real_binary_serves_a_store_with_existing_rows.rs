//! **The gap a double cannot close.**
//!
//! Every other suite here calls `jojobot::wiring::boot_store` directly, in
//! process. That proves the sequence's decisions, but it cannot reproduce the
//! actual outage: the bug lived in `main.rs`, reachable only by running the
//! `jojobot` binary itself, against a store that already holds a thing a
//! PREVIOUS process wrote — the exact state a restart is in, and the one no
//! in-process call reaches, because the kind set a fresh binary loads is a
//! fresh process's own.
//!
//! This spawns the real binary, located the same way every room in
//! `jojobot-exercise` locates it (`server_binary`, which also refuses a
//! binary older than the sources it is built from), against a real Dolt
//! store seeded by a separate process (this test, before the binary starts),
//! and asserts the binary reaches its own "serving" line rather than
//! crash-looping on a store that was perfectly fine.

use std::process::Stdio;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::memory::{EntityId, NewEntity};

use jojobot_adapters::testing::Scratch;

/// The real binary over the store in `state_dir`, as the service runs it.
fn spawn_binary(state_dir: &std::path::Path, store_port: u16) -> tokio::process::Child {
    let binary = jojobot_exercise::room::server_binary().expect("a jojobot binary to run");
    tokio::process::Command::new(&binary)
        .env("STATE_DIRECTORY", state_dir)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        // The serving line is an info event. An inherited RUST_LOG can filter it
        // out: the package build exports RUST_LOG="", which parses as a filter
        // with no directives and hides every info line.
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs")
}

#[tokio::test]
async fn the_real_server_binary_serves_a_store_a_previous_process_already_wrote_to() {
    let state_dir = jojobot_adapters::testing::scratch_path("jojobot-real-binary");
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    // The exact path `wiring::resolve_store_dir` derives from `STATE_DIRECTORY`.
    let db_dir = state_dir.join("db");
    let store_port = free_port();

    // **Seed the store as an EARLIER process would have**, then take that
    // process's own server down again. What the binary under test opens is a
    // store carrying a real thing, written by a process it was no part of — the
    // shape a restart is actually in, and the one the outage happened in.
    let mut seeding_server = Dolt::start(&db_dir, store_port)
        .await
        .expect("the store comes up");
    migrate::run(seeding_server.pool())
        .await
        .expect("the schema applies");
    {
        let world = jojobot_adapters::testing::TestStore::open(seeding_server.pool()).await;
        world
            .writes
            .add_entity(NewEntity::new(
                EntityId("bot:milhouse".into()),
                "Milhouse",
                "test",
            ))
            .await
            .expect("the preceding process writes")
            .written()
            .expect("admitted");
        world.writer().drain().await;
    }
    seeding_server.stop().await;
    // This process's own copy of the kind set must not leak past the seeding
    // above: the binary under test loads its own, in its own process, and a
    // case run after this one in this same test binary must not find it
    // already loaded.

    let mut child = spawn_binary(&state_dir, store_port);

    // `init_tracing`'s `fmt::layer()` writes to stdout by default.
    let serving = match jojobot_adapters::testing::wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    {
        Ok(serving) => serving,
        Err(failure) => panic!(
            "the real server {failure} (a boot is given {:?}), against a store holding a thing it \
             did not itself write — this is the exact class of the crash-loop this suite exists \
             to catch.",
            jojobot_exercise::room::READY_TIMEOUT
        ),
    };
    let http_port = serving.port();
    let mut lines = serving.stdout;
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

    // **The binary made the instance's own record at boot**, over a store that
    // held none: the path production takes, which no in-process seed call reaches.
    let surface =
        jojobot_exercise::surface::Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
            .await
            .expect("connecting to the real binary");
    let read = surface
        .call("recall", serde_json::json!({"subject": "topic:instance"}))
        .await;
    // **The thing the earlier process wrote is served too**: the boot kept what the store held
    // as well as adding its own record.
    let kept = surface
        .call("recall", serde_json::json!({"subject": "bot:milhouse"}))
        .await;
    surface.finish().await;
    let _ = child.start_kill();
    let _ = child.wait().await;
    assert!(
        read.contains("\"id\":\"topic:instance\"") && read.contains("\"source\":\"jojobot\""),
        "a store that held no instance record has one after the binary boots: {read}"
    );
    assert!(
        kept.contains("\"id\":\"bot:milhouse\"") && kept.contains("\"name\":\"Milhouse\""),
        "the bot a previous process wrote is served after the binary boots: {kept}"
    );

    drop(scratch);
}

#[tokio::test]
async fn the_real_server_binary_covers_the_log_it_begins_with_a_snapshot_at_boot() {
    let state_dir = jojobot_adapters::testing::scratch_path("jojobot-real-binary-fresh-log");
    std::fs::create_dir_all(&state_dir).expect("a scratch directory");
    let scratch = Scratch(state_dir.clone());
    let store_port = free_port();

    // The first boot of an empty store begins its log. It takes a snapshot of it
    // before it serves, so a kill right after leaves a log the snapshot covers.
    let mut seeding_server = Dolt::start(&state_dir.join("db"), store_port)
        .await
        .expect("the store comes up");
    migrate::run(seeding_server.pool())
        .await
        .expect("the schema applies");
    seeding_server.stop().await;

    let boot = |label: &'static str| {
        let state_dir = state_dir.clone();
        async move {
            let mut child = spawn_binary(&state_dir, store_port);
            let serving = jojobot_adapters::testing::wait_for_serving_line(
                &mut child,
                jojobot_exercise::room::READY_TIMEOUT,
                "serving http://",
            )
            .await
            .unwrap_or_else(|failure| panic!("the {label} boot {failure}"));
            let seen = serving.seen.clone();
            let _ = child.start_kill();
            let _ = child.wait().await;
            seen
        }
    };
    let said = |seen: &[String], what: &str| seen.iter().any(|line| line.contains(what));

    let first = boot("first").await;
    assert!(
        said(&first, "began the event log of an empty store"),
        "the first boot began the log:\n{}",
        first.join("\n")
    );
    assert!(
        said(&first, "snapshot taken after import"),
        "the first boot covered the new log with a snapshot:\n{}",
        first.join("\n")
    );

    let second = boot("second").await;
    assert!(
        !said(&second, "began the event log of an empty store"),
        "the second boot found the log begun:\n{}",
        second.join("\n")
    );
    assert!(
        !said(&second, "snapshot taken after import"),
        "a boot that began no log took a snapshot for it:\n{}",
        second.join("\n")
    );

    drop(scratch);
}
