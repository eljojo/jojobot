//! **A boot after the claims import reports a table a later build adds as a change of shape,
//! not as a fault.** On a store's first boot the import takes in whatever is there. On a later
//! boot the import is already done, so a migration a later build adds (here the snapshot table)
//! reaches a store that is already imported: the early seam opens the ledgers, and the log
//! names the shape change as information with its fingerprint, with no warning.
//!
//! **The case boots the real binary twice over one store.** The first boot imports and stops in
//! order. Then the snapshot table and its migration marker are removed, which is the state an
//! earlier build leaves, and the second boot is the one asserted. The in-process timing case
//! of `boot_logs_the_time_of_each_step.rs` takes the fresh-log branch and not this
//! already-imported one.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port};

/// **One boot of the real binary over the store, which serves and stops in order.**
/// Gives back the lines it logged up to its serving line.
fn boot(state: &Path, port: u16) -> Vec<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_jojobot"))
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").expect("a PATH to find the store"),
        )
        .env("STATE_DIRECTORY", state)
        .env("JOJOBOT_STORE_PORT", port.to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the binary runs");
    let mut log = BufReader::new(child.stdout.take().expect("stdout was piped"));
    let (said, lines) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        while matches!(log.read_line(&mut line), Ok(n) if n > 0) {
            if said.send(line.trim_end().to_string()).is_err() {
                return;
            }
            line.clear();
        }
    });
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut seen = Vec::new();
    let served = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) => {
                let served = line.contains("serving http://");
                seen.push(line);
                if served {
                    break true;
                }
            }
            Err(_) => break false,
        }
    };
    if !served {
        let _ = child.kill();
        let _ = child.wait();
        panic!("a boot never served:\n{}", seen.join("\n"));
    }
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success(), "the stop signal was not delivered");
    let ended = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait().expect("the child can be polled") {
            Some(status) => break status,
            None if Instant::now() > ended => {
                let _ = child.kill();
                panic!("a boot did not stop in order");
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(status.code(), Some(0), "the stop was not orderly");
    seen
}

/// The migration account reaches the seam that an imported store opens before teaching.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_after_the_import_reports_a_new_snapshot_table_as_a_shape_change() {
    let state = jojobot_adapters::testing::scratch_path("jojobot-snapshot-after-import");
    let path = state.join("db");
    std::fs::create_dir_all(&path).unwrap();
    let _scratch = Scratch(state.clone());
    let port = free_port();
    boot(&state, port);

    let mut store = Dolt::start(&path, port).await.unwrap();
    sqlx::query("DROP TABLE log_snapshot")
        .execute(store.pool())
        .await
        .unwrap();
    sqlx::query("DELETE FROM schema_migration WHERE version = '0125_log_snapshot'")
        .execute(store.pool())
        .await
        .unwrap();
    store.stop().await;

    let lines = boot(&state, port);
    assert!(
        lines.iter().any(|line| line.contains("open-ledgers")),
        "{lines:#?}"
    );
    let skips: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("reason="))
        .collect();
    assert!(
        skips
            .iter()
            .any(|line| line.contains("INFO") && line.contains("fingerprint")),
        "the migration account reaches the early seam boot: {lines:#?}"
    );
    assert!(
        !skips.iter().any(|line| line.contains("WARN")),
        "{lines:#?}"
    );
}
