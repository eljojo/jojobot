//! **The way back, with the real last release** — run by
//! `scripts/prove-store-copy` in CI, never by `make check`. The deployed build
//! fills a store, the copy step runs, this build upgrades the store, the copy
//! is put back and the deployed build reads everything it wrote.

use std::path::Path;
use std::process::Stdio;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../nix/modules/store-copy.sh"
);

struct Server {
    child: tokio::process::Child,
    surface: Surface,
    sid: String,
}

/// Start `binary` over the state directory and open a session on it.
async fn serve(binary: &str, state: &Path) -> Server {
    let mut child = tokio::process::Command::new(binary)
        .env("STATE_DIRECTORY", state)
        .env("JOJOBOT_STORE_PORT", free_port().to_string())
        .env("JOJOBOT_BIND", "127.0.0.1:0")
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        // A service manager ends every process of the unit on a stop, and this
        // stop ends only the server. The deployed build lets a `dolt` command
        // leave a child behind, which would write into the data directory after
        // the way back has moved it aside.
        .env("DOLT_DISABLE_EVENT_FLUSH", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("the server runs");
    let serving = wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("{binary} {failure}"));
    let port = serving.port();
    let mut lines = serving.stdout;
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    let surface = Surface::connect(&format!("http://127.0.0.1:{port}/mcp"))
        .await
        .expect("connecting");

    let boot = json!({"bot": "assistant", "brief": true});
    let mut booted = must(&surface, "start_here", boot).await;
    if booted["session"]["sid"].is_null() {
        let again = json!({"bot": "assistant", "brief": true, "resume": "new"});
        booted = must(&surface, "start_here", again).await;
    }
    let sid = booted["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("a session: {booted}"))
        .to_owned();
    Server {
        child,
        surface,
        sid,
    }
}

async fn must(surface: &Surface, verb: &str, arguments: Value) -> Value {
    let answer = surface
        .must(verb, arguments)
        .await
        .unwrap_or_else(|error| panic!("{verb}: {error:#}"));
    assert_ne!(answer["status"], "blocked", "{verb}: {answer}");
    answer
}

impl Server {
    async fn record(&self, slug: &str, claim: &str) {
        let thing = json!({
            "kind": "thing", "handle": slug, "name": slug, "source": "test", "sid": self.sid,
        });
        must(&self.surface, "add_entity", thing).await;
        let fact = json!({
            "subject": format!("thing:{slug}"), "content": claim, "sid": self.sid,
        });
        must(&self.surface, "capture", fact).await;
    }

    async fn recall(&self, slug: &str) -> String {
        let asked = json!({
            "subject": format!("thing:{slug}"), "facts": true, "reship": true, "sid": self.sid,
        });
        self.surface.call("recall", asked).await
    }

    /// Stop it as the service manager does, so the store closes itself.
    async fn stop(mut self) {
        self.surface.finish().await;
        let pid = self.child.id().expect("a running server").to_string();
        let sent = std::process::Command::new("kill")
            .arg(&pid)
            .status()
            .expect("kill runs");
        assert!(sent.success());
        self.child.wait().await.expect("the server exits");
    }
}

fn copy_step(state: &Path, build: &str) {
    let done = std::process::Command::new("bash")
        .arg(SCRIPT)
        .arg(build)
        .env("STATE_DIRECTORY", state)
        .env_remove("BASH_ENV")
        .status()
        .expect("bash runs the script");
    assert!(done.success(), "the copy step refused {build}");
}

#[tokio::test]
#[ignore = "run through `scripts/prove-store-copy`, never by `make check`"]
async fn the_last_release_reads_all_it_wrote_from_the_copy_put_back() {
    let old = std::env::var("STORE_COPY_OLD_BINARY")
        .expect("STORE_COPY_OLD_BINARY names the deployed build");
    let new = env!("CARGO_BIN_EXE_jojobot");
    let scratch = Scratch::new("store-copy-upgrade");
    let state = scratch.0.as_path();

    let server = serve(&old, state).await;
    server.record("homer-couch", "the couch is brown").await;
    server.stop().await;

    copy_step(state, new);
    let upgraded = serve(new, state).await;
    assert!(upgraded.recall("homer-couch").await.contains("brown"));
    upgraded.record("marge-vase", "the vase is green").await;
    upgraded.stop().await;

    let copies: Vec<_> = std::fs::read_dir(state.join("store-copies"))
        .expect("the copies")
        .map(|entry| entry.expect("a copy").path())
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    std::fs::rename(state.join("db"), state.join("db.set-aside")).expect("set aside");
    let put = std::process::Command::new("cp")
        .arg("-a")
        .arg(&copies[0])
        .arg(state.join("db"))
        .status()
        .expect("cp runs");
    assert!(put.success());

    let back = serve(&old, state).await;
    let kept = back.recall("homer-couch").await;
    assert!(kept.contains("brown"), "{kept}");
    let later = back.recall("marge-vase").await;
    assert!(!later.contains("green"), "{later}");
    back.stop().await;
}
