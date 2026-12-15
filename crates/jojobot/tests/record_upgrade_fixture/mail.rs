//! The deployed runner, with a sink that leaves one notification in retry.
use std::time::Duration;

use super::RecordingSurface;
use axum::{Json, Router, http::StatusCode, routing::post};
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

pub(super) async fn post_recorded_controls(surface: &RecordingSurface, sid: &str) {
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

pub(super) async fn wait_for_recorded_pushes(port: u16) {
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&format!("mysql://root@127.0.0.1:{port}/jojobot"))
        .await
        .expect("the deployed store can be observed");
    tokio::time::timeout(Duration::from_secs(300), async {
        loop {
            let rows: Vec<(String, String, i32)> = sqlx::query_as(
                "SELECT m.subject, p.state, p.attempts FROM push_outbox p \
             JOIN message m ON m.id = p.message_id \
             WHERE m.subject IN (?, ?) ORDER BY m.subject",
            )
            .bind(FAILED)
            .bind(SENT)
            .fetch_all(&pool)
            .await
            .expect("push controls are read without changing the store");
            if recorded_controls(&rows) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    })
    .await
    .expect("the deployed runner records both push controls within five minutes");
    pool.close().await;
}

fn recorded_controls(rows: &[(String, String, i32)]) -> bool {
    rows.iter()
        .any(|(subject, state, attempts)| subject == FAILED && state == "pending" && *attempts > 0)
        && rows
            .iter()
            .any(|(subject, state, _)| subject == SENT && state == "sent")
}

#[test]
fn recording_keeps_the_first_failed_attempt_and_the_sent_control() {
    // The deployed push_outbox records a failed attempt as pending with
    // attempts incremented and next_attempt_at set to the next retry.
    let failed = (FAILED.into(), "pending".into(), 1);
    let sent = (SENT.into(), "sent".into(), 0);
    assert!(recorded_controls(&[failed.clone(), sent.clone()]));
    assert!(!recorded_controls(&[failed]));
    assert!(!recorded_controls(std::slice::from_ref(&sent)));
    let untried = (FAILED.into(), "pending".into(), 0);
    assert!(!recorded_controls(&[untried, sent]));
    assert!(!recorded_controls(&[
        (FAILED.into(), "sent".into(), 1),
        (SENT.into(), "pending".into(), 1)
    ]));
    assert_eq!(
        notification_status(&json!({"title": FAILED})),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(notification_status(&json!({"title": SENT})), StatusCode::OK);
}
