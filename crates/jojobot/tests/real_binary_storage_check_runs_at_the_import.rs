//! **The storage check runs when an old store's rows are imported onto the log, and
//! never at an ordinary boot.** The damage classes are about rows written before the
//! import; every write after it lands its rows in the same transaction as its event.
//! The check scans every table, so an ordinary boot that ran it paid tens of seconds
//! over a production-sized store for a finding the import had already made.
//!
//! The store is the one an old build leaves: migrated, seeded, no log. The first boot
//! imports it and must report the check. The second boot has nothing to import and must
//! log neither the check's step nor its line. A real binary runs both, because a
//! process serves one store.

use std::process::Stdio;

use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::{Dolt, migrate};
use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};

async fn an_old_store(scratch: &Scratch, store_port: u16) {
    let mut store = Dolt::start(&scratch.0.join("db"), store_port)
        .await
        .expect("the store comes up with no binary over it");
    migrate::run(store.pool()).await.expect("the schema");
    let memory = DoltMemory::open(store.pool().clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    store.stop().await;
}

/// **One boot, read to its serving line and stopped in order**, so the store lets go of
/// its port before the next boot asks for it. Returns every line the boot printed.
async fn boot_and_stop(scratch: &Scratch, store_port: u16) -> Vec<String> {
    let binary = jojobot_exercise::room::server_binary().expect("the built jojobot binary");
    let mut child = tokio::process::Command::new(binary)
        .env("STATE_DIRECTORY", &scratch.0)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let serving = wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the binary {failure}"));
    let log = serving.seen.clone();
    let pid = child.id().expect("the binary runs");
    let sent = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .expect("kill runs");
    assert!(sent.success(), "the binary was sent the stop signal");
    tokio::time::timeout(std::time::Duration::from_secs(60), child.wait())
        .await
        .expect("the binary stops within a minute")
        .expect("the binary is reaped");
    log
}

fn names_the_check(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|line| line.contains("storage check:") || line.contains("step=\"storage-check\""))
        .collect()
}

#[tokio::test]
async fn the_import_boot_runs_the_storage_check_and_an_ordinary_boot_does_not() {
    let scratch = Scratch::new("storage-check-at-import");
    let store_port = free_port();
    an_old_store(&scratch, store_port).await;

    let importing = boot_and_stop(&scratch, store_port).await;
    assert!(
        importing
            .iter()
            .any(|line| line.contains("imported today's claims into the event log")),
        "the first boot imported: {importing:?}"
    );
    let ran = names_the_check(&importing);
    assert!(
        ran.iter().any(|line| line.contains("storage check:"))
            && ran
                .iter()
                .any(|line| line.contains("step=\"storage-check\"")),
        "the importing boot ran the check and logged its step: {importing:?}"
    );

    let ordinary = boot_and_stop(&scratch, store_port).await;
    assert!(
        ordinary
            .iter()
            .any(|line| line.contains("claims import: already done")),
        "the second boot imported nothing: {ordinary:?}"
    );
    let ran = names_the_check(&ordinary);
    assert!(ran.is_empty(), "an ordinary boot ran the check: {ran:?}");
}
