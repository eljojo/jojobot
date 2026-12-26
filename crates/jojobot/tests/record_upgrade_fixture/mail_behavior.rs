//! The mail behavior oracle comes from the deployed MCP, not today's mail adapter.
use super::RecordingSurface;
use serde_json::{Value, json};

type Pairs = Vec<(String, String)>;

fn recording_message(mut message: Value) -> Value {
    // The deployed composer omits null Option values. Both fields are nullable
    // in every state, including mail processed without ever being delivered.
    // The import oracle compares them with explicit Option values.
    if let Some(fields) = message.as_object_mut() {
        fields.entry("notes").or_insert(Value::Null);
        fields.entry("taken_by").or_insert(Value::Null);
    }
    message
}

fn message_is_complete(message: &Value) -> bool {
    message["state"].is_string()
        && message.get("taken_by").is_some()
        && message.get("notes").is_some()
}

#[test]
fn terminal_recording_new_message() {
    // deploy-9.3.5 wire::message_json + read_message's peer peek branch,
    // after answer::strip_nulls. A new message has neither notes nor a taker.
    let message = json!({
        "body": "alpha", "id": "alpha", "mailbox": "assistant",
        "sender": "bot:assistant", "sender_mail_waiting_at_send": 2,
        "sent_at": "2026-11-30T09:29:44.438355398Z", "state": "new",
        "taken": false, "seen_before": false
    });
    let recorded = recording_message(message.clone());
    assert!(message_is_complete(&recorded));
    let mut expected = message;
    expected["notes"] = Value::Null;
    expected["taken_by"] = Value::Null;
    assert_eq!(recorded, expected);
}

#[test]
fn terminal_recording_processed_without_delivery() {
    // The read_message payload printed by deploy-9.3.5 in job 28878;
    // the recorder had already materialized notes before printing it.
    let message = json!({
        "body": "will be processed", "id": "5w8pb4", "mailbox": "assistant",
        "notes": null, "seen_before": true, "sender": "bot:assistant",
        "sender_mail_waiting_at_send": 2,
        "sent_at": "2026-11-30T09:29:44.438355398Z", "state": "processed",
        "written_by_other_run": {"ended": true, "run": "bsegj6"}
    });
    let recorded = recording_message(message.clone());
    assert!(message_is_complete(&recorded));
    let mut expected = message;
    expected["taken_by"] = Value::Null;
    assert_eq!(recorded, expected);
    expected["taken_by"] = json!("reading");
    expected["notes"] = json!("acted on the recorded request");
    assert_eq!(recording_message(expected.clone()), expected);
}

#[test]
fn terminal_recording_keeps_absent_and_written_notes() {
    // Shape observed in run 7037's read_message answer for release-note mail;
    // the id and body are shortened because only the envelope matters here.
    let message = json!({
        "id": "alpha", "mailbox": "assistant", "sender": "jojobot",
        "sent_at": "2026-11-30T08:02:10.774105063Z", "state": "read",
        "seen_before": true, "taken_by": "posting",
        "sender_mail_waiting_at_send": null,
        "subject": "What changed: 20 notes (1 of 3)", "body": "alpha"
    });
    let recorded = recording_message(message.clone());
    assert!(message_is_complete(&recorded));
    assert_eq!(recorded.get("notes"), Some(&Value::Null));
    let mut expected = message;
    expected["notes"] = Value::Null;
    assert_eq!(recorded, expected);
    expected["notes"] = json!("acted on the recorded request");
    assert_eq!(recording_message(expected.clone()), expected);
}

async fn boot(surface: &RecordingSurface, bot: &str) -> String {
    let answer = surface
        .must("start_here", json!({"bot": bot, "brief": true}))
        .await
        .expect("the recorded bot boots");
    answer["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the bot boot supplies a session: {answer}"))
        .into()
}

async fn post(
    surface: &RecordingSurface,
    sid: &str,
    to: &str,
    subject: &str,
    extra: Value,
) -> String {
    let mut args = json!({"sid": sid, "to": to, "subject": subject, "body": subject});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let answer = surface
        .must("post_message", args)
        .await
        .expect("bot mail posts");
    answer["id"]
        .as_str()
        .expect("the post names its message")
        .into()
}

/// Each transition is made by the deployed verbs, including the two implicit closures.
pub(super) async fn seed(surface: &RecordingSurface, assistant: &str) -> (Pairs, Pairs) {
    for (handle, name) in [("alpha", "Alpha"), ("beta", "Beta")] {
        super::add_screened(
            surface,
            json!({"kind": "bot", "handle": handle,
            "name": name, "source": "test", "sid": assistant}),
        )
        .await
        .expect("the bot-mail controls have owners");
    }
    let alpha = boot(surface, "alpha").await;
    let beta = boot(surface, "beta").await;
    let request = post(surface, &alpha, "beta", "alpha request", json!({})).await;
    surface
        .must("read_message", json!({"sid": beta, "message_id": request}))
        .await
        .expect("the request is taken by reading");
    let reply = post(
        surface,
        &beta,
        "alpha",
        "beta reply",
        json!({"in_reply_to": request}),
    )
    .await;
    // This post takes alpha's waiting reply by posting, as a real exchange does.
    let processed = post(surface, &alpha, "beta", "alpha processed", json!({})).await;
    surface
        .must(
            "mark_processed",
            json!({"sid": beta, "message_id": processed,
        "notes": "acted on the recorded request"}),
        )
        .await
        .expect("explicit processing succeeds");
    let read = post(surface, &alpha, "beta", "alpha read", json!({})).await;
    surface
        .must("read_message", json!({"sid": beta, "message_id": read}))
        .await
        .expect("one control stays read");
    let replaced = post(surface, &alpha, "beta", "alpha original", json!({})).await;
    post(
        surface,
        &alpha,
        "beta",
        "alpha replacement",
        json!({"supersedes": replaced}),
    )
    .await;
    let controls = vec![
        (request, "processed".into()),
        (processed, "processed".into()),
        (read, "read".into()),
        (replaced, "superseded".into()),
        (reply, "read".into()),
    ];
    (
        controls,
        vec![
            ("bot:assistant".into(), assistant.into()),
            ("bot:alpha".into(), alpha),
            ("bot:beta".into(), beta),
        ],
    )
}

/// The store supplies only message ids in the three seeded bot boxes. Every expected
/// behavior below is the deployed answer; other fixture bots hold no mail.
/// The operator is deliberately excluded: no bot reads that box.
pub(super) async fn record(
    surface: &RecordingSurface,
    port: u16,
    sessions: &[(String, String)],
    controls: &[(String, String)],
) -> Value {
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&format!("mysql://root@127.0.0.1:{port}/jojobot"))
        .await
        .expect("the recording inventory can be read");
    let mut boxes = Vec::new();
    let mut observed = std::collections::BTreeMap::new();
    for (owner, sid) in sessions {
        let delivery = surface
            .must("read_mailbox", json!({"sid": sid, "new_only": false}))
            .await
            .expect("the bot takes its own delivery");
        // The gate compares the order of the rows recording only, so that one must be
        // whole. A build that keeps mail in the log has release notes too large for one
        // answer: the answer names the rest, after the ones it shows.
        assert!(
            delivery.get("not_shown").is_none() || !super::store::has_table(&pool, "message").await,
            "delivery must be whole: {delivery}"
        );
        let mut order: Vec<_> = delivery["messages"]
            .as_array()
            .expect("a delivery has messages")
            .iter()
            .map(|m| m["id"].as_str().expect("a delivered id").to_string())
            .collect();
        if let Some(rest) = delivery["not_shown"]["ids"].as_array() {
            order.extend(
                rest.iter()
                    .map(|id| id.as_str().expect("a delivered id").to_string()),
            );
        }
        // Take the final counts and histories after delivery, so the oracle and dump
        // describe the same state. A count alone would describe the pre-delivery box.
        let counts = surface
            .must("read_mailbox", json!({"sid": sid, "counts_only": true}))
            .await
            .expect("the bot counts its own box");
        let name = counts["mailbox"]
            .as_str()
            .expect("the served box has a name");
        let ids = super::store::message_ids(&pool, name).await;
        let mut messages = Vec::new();
        for id in ids {
            // Set-aside cards have a refusal instead of a readable message. Keep that
            // deployed answer too; the plain-SQL oracle holds their complete raw rows.
            let message = recording_message(
                serde_json::from_str(
                    &surface
                        .call("read_message", json!({"sid": sid, "message_id": id}))
                        .await,
                )
                .expect("message answer is JSON"),
            );
            let history: Value = serde_json::from_str(
                &surface
                    .call(
                        "read_message",
                        json!({"sid": sid, "message_id": id, "history": true}),
                    )
                    .await,
            )
            .expect("history answer is JSON");
            assert!(
                message["transport_error"].is_null() && history["transport_error"].is_null(),
                "the oracle must not record a failed transport: {message} {history}"
            );
            let set_aside = counts["quarantined"]["ids"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|held| held.as_str() == Some(id.as_str())));
            if !set_aside {
                assert_ne!(message["status"], "blocked", "{message}");
                assert_eq!(message["id"], id);
                assert!(
                    message_is_complete(&message),
                    "the deployed message is complete: {message}"
                );
                assert!(
                    history["history"]["events"].is_array(),
                    "the deployed history reads: {history}"
                );
            }
            observed.insert(id.clone(), message.clone());
            messages.push(json!({"id": id, "message": message, "history": history}));
        }
        boxes.push(
            json!({"name": name, "owner": owner, "counts": counts["counts"],
            "quarantined": counts["quarantined"], "delivery_order": order, "messages": messages}),
        );
    }
    for (id, state) in controls {
        assert_eq!(
            observed[id]["state"], *state,
            "the recorded control must reach its state: {id}"
        );
    }
    let by_subject = |subject: &str| {
        observed
            .values()
            .find(|message| message["subject"] == subject)
            .expect("the control is recorded")
    };
    assert_eq!(by_subject("alpha read")["taken_by"], "reading");
    assert_eq!(by_subject("beta reply")["taken_by"], "posting");
    assert_eq!(
        by_subject("alpha processed")["notes"],
        "acted on the recorded request"
    );
    assert!(
        by_subject("alpha request")["notes"]
            .as_str()
            .is_some_and(|notes| !notes.is_empty()),
        "reply closure must record its processing note"
    );
    pool.close().await;
    json!({"version": 1, "boxes": boxes})
}
