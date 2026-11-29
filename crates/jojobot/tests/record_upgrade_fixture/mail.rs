//! The deployed runner, with a sink that refuses one notification until it expires.
use std::time::Duration;

use axum::{Json, Router, http::StatusCode, routing::post};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

const FAILED: &str = "alpha push expires";
const SENT: &str = "beta push arrives";

pub(super) struct Sink {
    pub url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Sink {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("the recording sink binds");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/",
            post(|Json(body): Json<Value>| async move { notification_status(&body) }),
        );
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("the sink serves");
        });
        Self { url, task }
    }
}

fn notification_status(body: &Value) -> StatusCode {
    if body["title"] == SENT {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

pub(super) async fn post_terminal_controls(surface: &Surface, sid: &str) {
    surface
        .must(
            "add_entity",
            json!({"kind": "person", "handle": "milhouse",
            "name": "Milhouse", "source": "test", "sid": sid}),
        )
        .await
        .expect("the recording operator exists");
    surface
        .must(
            "capture",
            json!({"subject": "topic:instance",
            "content": "the recording operator", "provenance": "testimony",
            "sets": {"operator": "person:milhouse"}, "sid": sid}),
        )
        .await
        .expect("the recording names its operator");
    // The failed push ages while the rest of the recording is seeded.
    for subject in [FAILED, SENT] {
        surface
            .must(
                "post_message",
                json!({"to": "person:milhouse",
                "subject": subject, "body": subject, "sid": sid}),
            )
            .await
            .expect("the operator post writes its push intent");
    }
}

pub(super) async fn wait_for_terminal_pushes(port: u16) {
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&format!("mysql://root@127.0.0.1:{port}/jojobot"))
        .await
        .expect("the deployed store can be observed");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3900);
    loop {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT m.subject, p.state FROM push_outbox p JOIN message m ON m.id = p.message_id \
             WHERE m.subject IN (?, ?) ORDER BY m.subject",
        )
        .bind(FAILED)
        .bind(SENT)
        .fetch_all(&pool)
        .await
        .expect("terminal controls are read without changing the store");
        if terminal_controls(&rows) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the deployed runner did not finish both push controls within 65 minutes: {rows:?}"
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    pool.close().await;
}

fn terminal_controls(rows: &[(String, String)]) -> bool {
    rows.iter()
        .any(|(subject, state)| subject == FAILED && state == "abandoned")
        && rows
            .iter()
            .any(|(subject, state)| subject == SENT && state == "sent")
}

#[test]
fn terminal_recording_requires_both_named_outcomes() {
    let failed = (FAILED.into(), "abandoned".into());
    let sent = (SENT.into(), "sent".into());
    assert!(terminal_controls(&[failed.clone(), sent.clone()]));
    assert!(!terminal_controls(&[failed]));
    assert!(!terminal_controls(&[sent]));
    assert!(!terminal_controls(&[
        (FAILED.into(), "sent".into()),
        (SENT.into(), "abandoned".into())
    ]));
    assert!(!terminal_controls(&[
        (FAILED.into(), "pending".into()),
        (SENT.into(), "sent".into())
    ]));
    assert_eq!(
        notification_status(&json!({"title": FAILED})),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(notification_status(&json!({"title": SENT})), StatusCode::OK);
}
