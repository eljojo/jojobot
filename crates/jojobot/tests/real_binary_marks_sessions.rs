//! **The store's own history marks where a session starts and ends** (rule 197),
//! so a person with the store's tooling can see what changed between the two.
//! Nothing jojobot serves reads the marks, so these cases read the store's log.

use std::process::Stdio;
use std::time::Duration;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

#[tokio::test]
async fn a_session_start_leaves_a_store_mark() {
    let server = Server::start("session-start-mark").await;
    let (sid, run) = server.boot(json!({})).await;
    // A boot issues a key. The run starts at its first write.
    server.write(&sid).await;

    server
        .wait_for_mark(&format!("session {run} (bot:assistant) opened"))
        .await;
    server.stop().await;
}

#[tokio::test]
async fn a_session_end_leaves_a_store_mark() {
    let server = Server::start("session-end-mark").await;
    let (sid, wrapped) = server.boot(json!({"today": "2030-01-01"})).await;
    server.write(&sid).await;
    server
        .surface
        .must(
            "wrap_session",
            json!({"sid": sid, "story": "the run that wraps"}),
        )
        .await
        .expect("the run wraps");
    server
        .wait_for_mark(&format!("session {wrapped} (bot:assistant) ended wrapped"))
        .await;

    // A run left open is ended by the sweep of a boot on a later day.
    let (sid, left) = server
        .boot(json!({"today": "2030-01-01", "resume": "new"}))
        .await;
    server.write(&sid).await;
    server
        .surface
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "today": "2030-01-10"}),
        )
        .await
        .expect("the later boot sweeps");
    server
        .wait_for_mark(&format!("session {left} (bot:assistant) ended abandoned"))
        .await;
    server.stop().await;
}

struct Server {
    child: tokio::process::Child,
    surface: Surface,
    store: sqlx::MySqlPool,
    _scratch: Scratch,
}

impl Server {
    async fn start(named: &str) -> Self {
        let scratch = Scratch::new(named);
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
        wait_for_serving_line(
            &mut child,
            jojobot_exercise::room::READY_TIMEOUT,
            "serving http://",
        )
        .await
        .unwrap_or_else(|failure| panic!("the binary {failure}"));
        let surface = Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
            .await
            .expect("connecting to the binary");
        let store = sqlx::mysql::MySqlPoolOptions::new()
            .max_connections(1)
            .connect_lazy(&format!("mysql://root@127.0.0.1:{store_port}/jojobot"))
            .expect("a pool on the binary's store");
        Server {
            child,
            surface,
            store,
            _scratch: scratch,
        }
    }

    /// Boot the shipped assistant, and hand back its key and the run's name.
    async fn boot(&self, extra: Value) -> (String, String) {
        let mut arguments = json!({"bot": "assistant", "brief": true});
        for (key, value) in extra.as_object().expect("an object of arguments") {
            arguments[key] = value.clone();
        }
        let started = self
            .surface
            .must("start_here", arguments)
            .await
            .expect("the shipped assistant boots");
        let session = |key: &str| {
            started["session"][key]
                .as_str()
                .unwrap_or_else(|| panic!("the boot names its session: {started}"))
                .to_string()
        };
        (session("sid"), session("run"))
    }

    /// One journal beat, the run's first write.
    async fn write(&self, sid: &str) {
        self.surface
            .must("journal", json!({"sid": sid, "entry": "a beat"}))
            .await
            .expect("the run writes");
    }

    /// The job that commits a boundary answers before it marks, so the answer comes first.
    async fn wait_for_mark(&self, message: &str) {
        let mut marks = Vec::<String>::new();
        let found = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                marks = sqlx::query_scalar("SELECT message FROM dolt_log")
                    .fetch_all(&self.store)
                    .await
                    .expect("the store's history reads");
                if marks.iter().any(|mark| mark.contains(message)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(found.is_ok(), "no mark '{message}' in {marks:?}");
    }

    async fn stop(mut self) {
        self.store.close().await;
        self.surface.finish().await;
        self.child.start_kill().expect("the binary stops");
        self.child.wait().await.expect("the binary is reaped");
    }
}
