//! **A renewal of a role's lease holds on the server that starts next.**
//!
//! A plain renewal writes no event. It is kept in a row of the store, and the
//! boot lays that row over the State it replays from the log. These cases run the
//! boot of the served binary over a real store, on a clock that each start moves.

use std::path::Path;
use std::time::Duration;

use jojobot::{AppState, build_app};
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// The day every start acts out.
const DAY: &str = "2026-06-01";

struct Served {
    store: Dolt,
    surface: Surface,
    stop: CancellationToken,
    serving: tokio::task::JoinHandle<()>,
}

/// **One start of the server over the store in `dir`.** A stated clock continues
/// after the newest stamp the store holds, and then runs `ahead` of it. The
/// start must read `expected` minutes after the midnight of [`DAY`].
async fn start(dir: &Path, ahead: u64, expected: u64) -> Served {
    let day: jiff::civil::Date = DAY.parse().expect("a day");
    let began = jiff::Timestamp::now()
        .checked_sub(jiff::SignedDuration::from_mins(
            i64::try_from(ahead).expect("minutes"),
        ))
        .expect("a moment");
    let booted = jojobot::wiring::boot_store(dir, free_port(), Clock::Stated { day, began })
        .await
        .expect("the boot stands");
    let midnight = day
        .to_zoned(jiff::tz::TimeZone::UTC)
        .expect("a midnight")
        .timestamp();
    let reads_minutes = booted.clock.now().duration_since(midnight).as_mins();
    assert_eq!(
        u64::try_from(reads_minutes).ok(),
        Some(expected),
        "the clock of this start: {}",
        booted.clock.now()
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let addr = listener.local_addr().expect("an address");
    let state = AppState {
        apps: Default::default(),
        metrics: None,
        resource: format!("http://{addr}/mcp"),
        issuer: None,
        validator: None,
        metadata_url: format!("http://{addr}/.well-known/oauth-protected-resource"),
        writes: booted.writes,
        reads: booted.reads,
        search: booted.search,
        session_log: booted.mailboxes.sessions(),
        counting: booted.counting.clone(),
        mailboxes: booted.mailboxes,
        teachings: booted.teachings,
        requests: Some(booted.requests),
        registry: booted.registry,
        ui: None,
        clock: booted.clock,
        quiet_after: None,
    };
    let stop = CancellationToken::new();
    let app = build_app(state, stop.child_token());
    let shutdown = stop.clone();
    let serving = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .expect("the server serves");
    });
    let surface = Surface::connect(&format!("http://{addr}/mcp"))
        .await
        .expect("a connection");
    Served {
        store: booted.store,
        surface,
        stop,
        serving,
    }
}

impl Served {
    async fn call(&self, tool: &str, arguments: Value) -> Value {
        let text = self.surface.call(tool, arguments).await;
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("an answer in JSON ({e}): {text}"))
    }

    /// The renewals the store holds in their own rows.
    async fn renewal_rows(&self) -> Vec<(String, String)> {
        sqlx::query_as("SELECT role, moment FROM role_lease_heartbeat")
            .fetch_all(self.store.pool())
            .await
            .expect("the rows read")
    }

    async fn end(mut self) {
        self.surface.finish().await;
        self.stop.cancel();
        if tokio::time::timeout(Duration::from_secs(10), &mut self.serving)
            .await
            .is_err()
        {
            self.serving.abort();
        }
        self.store.stop().await;
    }
}

fn claim_of_another_run() -> Value {
    json!({"bot": "gamma", "brief": true, "claim": "carpool", "resume": "new"})
}

/// A first start on which bot gamma claims the role. Answers the run that holds
/// it and the key of that run.
async fn claimed(dir: &Path) -> (Value, String) {
    let first = start(dir, 0, 0).await;
    let door = first
        .call("start_here", json!({"bot": "assistant", "brief": true}))
        .await;
    let sid = door["session"]["sid"].as_str().expect("a sid").to_string();
    let added = first
        .call(
            "add_entity",
            json!({"kind": "bot", "handle": "gamma", "name": "Gamma",
                   "source": "user-named", "sid": sid}),
        )
        .await;
    assert_ne!(added["status"], "blocked", "{added}");
    let rider = first
        .call(
            "add_entity",
            json!({"kind": "person", "handle": "lisa", "name": "Lisa",
                   "source": "user-named", "sid": sid}),
        )
        .await;
    assert_ne!(rider["status"], "blocked", "{rider}");
    let taken = first
        .call(
            "start_here",
            json!({"bot": "gamma", "brief": true, "claim": "carpool"}),
        )
        .await;
    assert_eq!(taken["session"]["claim"]["status"], "taken", "{taken}");
    let holder = taken["session"]["run"].clone();
    let key = taken["session"]["sid"].as_str().expect("a sid").to_string();
    // An entry the holder can rewrite on a later start.
    let began = first
        .call("journal", json!({"entry": "took the carpool", "sid": key}))
        .await;
    assert_ne!(began["status"], "blocked", "{began}");
    first.end().await;
    (holder, key)
}

fn state_dir(name: &str) -> Scratch {
    let path = jojobot_adapters::testing::scratch_path(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("a scratch directory");
    Scratch(path)
}

/// Claim at 0, restart, write at 40, restart: the role is refused at 46, which
/// is past the lease of the claim and inside the lease the write renewed. It is
/// free at 90.
async fn the_write_keeps_the_role(name: &str, tool: &str, mut arguments: Value) {
    let dir = state_dir(name);
    let (holder, key) = claimed(&dir.0).await;

    let second = start(&dir.0, 40, 40).await;
    arguments["sid"] = json!(key);
    let written = second.call(tool, arguments).await;
    assert_ne!(written["status"], "blocked", "{written}");
    let rows = second.renewal_rows().await;
    assert_eq!(rows.len(), 1, "the renewal has its own row: {rows:?}");
    second.end().await;

    let third = start(&dir.0, 6, 46).await;
    let early = third.call("start_here", claim_of_another_run()).await;
    assert_eq!(early["session"]["claim"]["status"], "refused", "{early}");
    assert_eq!(early["session"]["claim"]["holder"], holder, "{early}");
    third.end().await;

    let fourth = start(&dir.0, 44, 90).await;
    let late = fourth.call("start_here", claim_of_another_run()).await;
    assert_eq!(late["session"]["claim"]["status"], "taken", "{late}");
    fourth.end().await;
}

#[tokio::test]
async fn a_journal_entry_keeps_the_role_on_the_next_start() {
    the_write_keeps_the_role(
        "jojobot-renewal-journal",
        "journal",
        json!({"entry": "still driving"}),
    )
    .await;
}

#[tokio::test]
async fn a_rewritten_entry_keeps_the_role_on_the_next_start() {
    the_write_keeps_the_role(
        "jojobot-renewal-amend",
        "amend_journal",
        json!({"entry": "took the long way"}),
    )
    .await;
}

#[tokio::test]
async fn a_capture_keeps_the_role_on_the_next_start() {
    the_write_keeps_the_role(
        "jojobot-renewal-capture",
        "capture",
        json!({"subject": "person:lisa", "content": "rides on Fridays"}),
    )
    .await;
}

/// The control of the cases above: the same write at 40, and then the row is
/// taken out of the store. The claim at 46 is taken, so the row is what carries
/// the renewal to the next start.
#[tokio::test]
async fn a_renewal_whose_row_is_gone_leaves_the_role_free_at_46() {
    let dir = state_dir("jojobot-renewal-row-gone");
    let (_, key) = claimed(&dir.0).await;

    let second = start(&dir.0, 40, 40).await;
    let written = second
        .call("journal", json!({"entry": "still driving", "sid": key}))
        .await;
    assert_ne!(written["status"], "blocked", "{written}");
    let gone = sqlx::query("DELETE FROM role_lease_heartbeat")
        .execute(second.store.pool())
        .await
        .expect("the row is deleted");
    assert_eq!(gone.rows_affected(), 1, "the write kept one row");
    second.end().await;

    let third = start(&dir.0, 6, 46).await;
    let taken = third.call("start_here", claim_of_another_run()).await;
    assert_eq!(taken["session"]["claim"]["status"], "taken", "{taken}");
    third.end().await;
}
