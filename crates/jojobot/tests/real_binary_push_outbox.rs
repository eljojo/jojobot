//! The configured binary delivers operator mail through the durable mail log.
//! The stand-in records the publish before answering late, so seeing the HTTP
//! request alone cannot stand in for the push reaching its final state.

use std::process::Stdio;
use std::time::Duration;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_domain::log::mail::{MailEvent, PushEnd};
use jojobot_exercise::surface::Surface;
use serde_json::json;

mod support;

#[tokio::test]
async fn the_real_binary_pushes_operator_mail_and_marks_its_outbox_sent_after_a_late_answer() {
    push_outbox(None).await;
}

#[tokio::test]
async fn the_configured_push_retry_window_ends_a_failed_push_and_keeps_a_sent_push() {
    push_outbox(Some("2")).await;
}

async fn push_outbox(window: Option<&str>) {
    let scratch = Scratch::new("binary-push-outbox");
    let http_port = free_port();
    let store_port = free_port();
    let ntfy = support::FakeNtfy::start().await;
    ntfy.answer_late(Duration::from_millis(1500));

    let binary = jojobot_exercise::room::server_binary().expect("the built jojobot binary");
    let mut command = tokio::process::Command::new(binary);
    if let Some(window) = window {
        command.env("JOJOBOT_PUSH_RETRY_WINDOW_SECS", window);
    } else {
        command.env_remove("JOJOBOT_PUSH_RETRY_WINDOW_SECS");
    }
    let mut child = command
        .env("STATE_DIRECTORY", &scratch.0)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", format!("127.0.0.1:{http_port}"))
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("JOJOBOT_NTFY_URL", &ntfy.url)
        .env("JOJOBOT_NTFY_TOPIC", "phone")
        .env_remove("JOJOBOT_NTFY_TOKEN")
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
    .unwrap_or_else(|failure| panic!("the configured binary {failure}"));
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
    surface
        .must(
            "add_entity",
            json!({"kind": "person", "handle": "ned-flanders", "name": "Ned Flanders",
                   "source": "user-named", "sid": sid}),
        )
        .await
        .expect("the operator is added");
    surface
        .must(
            "capture",
            json!({
                "subject": "bot:defrag", "content": "who manages this bot",
                "sets": {"reports_to": "bot:assistant"}, "sid": sid,
            }),
        )
        .await
        .expect("the assistant heads the fixture chart");
    surface
        .must(
            "capture",
            json!({"subject": "topic:instance", "content": "who the operator is",
                   "provenance": "testimony", "sets": {"operator": "person:ned-flanders", "operator_posters": "bot:assistant"},
                   "sid": sid}),
        )
        .await
        .expect("the instance names its operator");
    let posted = surface
        .must(
            "post_message",
            json!({"to": "person:ned-flanders", "subject": "the lease",
                   "body": "it is signed", "sid": sid}),
        )
        .await
        .expect("the operator's mail lands");
    let id = posted["id"]
        .as_str()
        .unwrap_or_else(|| panic!("the post hands back its id: {posted}"));

    let live = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_lazy(&format!("mysql://root@127.0.0.1:{store_port}/jojobot"))
        .expect("a pool on the binary's store");
    wait_for_pushes(&live, &[id], &[(id.to_string(), PushEnd::Sent)]).await;
    let published = ntfy.published();
    assert_eq!(published.len(), 1, "one push for the post: {published:?}");
    assert_eq!(published[0].body["topic"], "phone");
    assert_eq!(published[0].body["title"], "the lease");
    assert!(
        published[0].body["message"]
            .as_str()
            .expect("the push carries text")
            .contains("it is signed"),
        "the posted body reaches the phone: {published:?}"
    );

    if window.is_some() {
        ntfy.go_down();
        let failed = surface
            .must(
                "post_message",
                json!({
                    "to": "person:ned-flanders", "subject": "the failed push",
                    "body": "a second message", "sid": sid
                }),
            )
            .await
            .expect("the second operator post lands");
        let failed_id = failed["id"].as_str().expect("the second post has an id");
        wait_for_pushes(
            &live,
            &[id, failed_id],
            &[
                (id.to_string(), PushEnd::Sent),
                (failed_id.to_string(), PushEnd::Abandoned),
            ],
        )
        .await;
        assert_eq!(
            ntfy.published().len(),
            1,
            "the failed push was not delivered"
        );
        // A server that is down publishes nothing, so only the count shows a try.
        assert!(
            ntfy.attempts() >= 2,
            "the failed push was tried: {} attempts",
            ntfy.attempts()
        );
    }
    live.close().await;
    surface.finish().await;
    child.start_kill().expect("the binary stops");
    child.wait().await.expect("the binary is reaped");
}

async fn wait_for_pushes(
    live: &sqlx::MySqlPool,
    queued_expected: &[&str],
    finished_expected: &[(String, PushEnd)],
) {
    // The runner appends PushFinished after the late answer. Stopping at the
    // first publish would race that write and leave the push pending.
    let queued_expected: Vec<String> = queued_expected.iter().map(|id| id.to_string()).collect();
    let mut observed = (Vec::<String>::new(), Vec::<(String, PushEnd)>::new());
    let ended = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
            )
            .fetch_all(live)
            .await
            .expect("the live log reads");
            let mut queued = Vec::new();
            let mut finished = Vec::new();
            for payload in payloads {
                for bytes in jojobot_adapters::testing::stored_members(&payload) {
                    let Some(event) = jojobot_adapters::family_codec::decode_own::<MailEvent>(&bytes)
                        .expect("the mail member reads")
                    else {
                        continue;
                    };
                    match event.payload {
                        MailEvent::PushQueued { message, .. } => queued.push(message.to_string()),
                        MailEvent::PushFinished { message, outcome, .. } => {
                            finished.push((message.to_string(), outcome));
                        }
                        _ => {}
                    }
                }
            }
            assert!(
                queued_expected.starts_with(&queued),
                "unexpected push queued: {queued:?}"
            );
            assert!(
                finished_expected.starts_with(&finished),
                "unexpected push end: {finished:?}"
            );
            if finished == finished_expected {
                assert_eq!(queued, queued_expected, "every finished push was queued");
                break;
            }
            observed = (queued, finished);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    ended.unwrap_or_else(|_| {
        panic!(
            "pushes did not finish within 30 seconds: {observed:?}; expected {finished_expected:?}"
        )
    });
}
