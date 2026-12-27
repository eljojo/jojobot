//! Cases for the third path: one run, from its start to its wrap.

use jiff::Timestamp;
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::mailbox::MailboxName;
use jojobot_domain::memory::{EntityId, MemoryError};
use serde_json::json;

use crate::harness::*;
use crate::memory::testing::ensure;
use crate::*;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 1, 1)
}

/// Whether a code reached any box, and whether the answer names a challenge.
async fn code_left(jojobot: &Jojobot) -> (bool, String) {
    let answer = jojobot
        .ask_for_code(&EntityId("bot:gamma".into()), day())
        .await
        .expect("ask answers");
    let body = json_of(&answer);
    let mail = jojobot.mailboxes.scan_messages().await.expect("scan ok");
    let sent = mail.iter().any(|message| message.body.contains("Code: "));
    let made = body["challenge"]["handle"].is_string();
    (sent || made, body.to_string())
}

#[tokio::test]
async fn k1_an_operator_record_that_names_a_bot_gets_no_code() {
    let (jojobot, served) = handler_staged();
    for thing in ["bot:gamma", "bot:otto", "topic:instance"] {
        ensure(&jojobot, thing).await;
    }
    served.fields_past_the_guard("topic:instance", &[("operator", "bot:otto")]);

    let (left, answer) = code_left(&jojobot).await;
    assert!(!left, "{answer}");
}

#[tokio::test]
async fn k2_an_operator_with_several_boxes_gets_no_code() {
    let jojobot = handler();
    ensure(&jojobot, "bot:gamma").await;
    crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
    for name in ["omega", "sigma"] {
        let opened = jojobot
            .mailboxes
            .create_mailbox(
                &MailboxName(name.into()),
                &EntityId("person:milhouse".into()),
                None,
            )
            .await
            .expect("the box answers");
        assert!(
            matches!(opened, jojobot_domain::mailbox::Guarded::Written(_)),
            "{opened:?}"
        );
    }

    let (left, answer) = code_left(&jojobot).await;
    assert!(!left, "{answer}");
    // The refusal names the boxes, so a person can repair them.
    assert!(
        answer.contains("omega") && answer.contains("sigma"),
        "{answer}"
    );
}

/// One call through the dispatch, which is where a request id is kept.
async fn dispatched(server: &Jojobot, verb: &str, args: serde_json::Value) -> serde_json::Value {
    use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
    let request = serde_json::from_value(json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": verb, "arguments": args}
    }))
    .expect("a request");
    let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
    let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
    let reply = replies.recv().await.expect("a reply");
    let reply = serde_json::to_value(reply).expect("a reply as JSON");
    running.cancel().await.expect("the server stops");
    let text = reply["result"]["content"][0]["text"].as_str();
    let text = text.unwrap_or_else(|| panic!("a tool body: {reply}"));
    serde_json::from_str(text).expect("a JSON body")
}

#[tokio::test]
async fn k3_a_start_sent_again_under_its_request_id_hands_out_no_stored_key() {
    let (jojobot, served) = handler_staged();
    let jojobot = jojobot.with_requests(served.requests());
    ensure(&jojobot, "bot:gamma").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let start = json!({"bot": "gamma", "resume": "new", "sid": sid, "request_id": "alpha"});
    let mut keys = Vec::new();
    for _ in 0..2 {
        let body = dispatched(&jojobot, "start_here", start.clone()).await;
        keys.push(body["session"]["sid"].as_str().map(str::to_string));
        assert!(keys.last().is_some_and(Option::is_some), "{body}");
    }
    assert_ne!(keys[0], keys[1]);
}

#[tokio::test]
async fn k4_a_code_asked_again_under_one_request_id_is_told_the_first_still_stands() {
    let (jojobot, served) = handler_staged();
    let jojobot = jojobot.with_requests(served.requests());
    ensure(&jojobot, "bot:gamma").await;
    crate::mailboxes::testing::name_the_operator(&jojobot, "milhouse").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let ask = json!({"bot": "gamma", "ask_for_code": true, "sid": sid, "request_id": "sigma"});
    let first = dispatched(&jojobot, "start_here", ask.clone()).await;
    assert!(first["challenge"]["handle"].is_string(), "{first}");
    let again = dispatched(&jojobot, "start_here", ask).await;
    assert_eq!(again["status"], "blocked", "{again}");
}

#[tokio::test]
async fn k5_another_run_reusing_the_request_id_of_a_start_writes_its_own_entry() {
    let (jojobot, served) = handler_staged();
    let jojobot = jojobot.with_requests(served.requests());
    ensure(&jojobot, "bot:gamma").await;
    let sid = writing_as_bot(&jojobot, "bot:gamma");
    let start = json!({"bot": "gamma", "resume": "new", "sid": sid, "request_id": "1"});
    let started = dispatched(&jojobot, "start_here", start).await;
    assert!(started["session"]["sid"].is_string(), "{started}");
    let entry = json!({"entry": "sigma", "sid": sid, "request_id": "1"});
    let answer = dispatched(&jojobot, "journal", entry).await;
    assert!(answer["session"]["sid"].is_null(), "{answer}");
    assert_ne!(answer["status"], "blocked", "{answer}");
}

/// A home for lease renewals that fails the first renewal it is asked to keep, and counts the
/// ones it keeps after that.
#[derive(Default)]
struct FailsOnce {
    failure: std::sync::Mutex<Option<MemoryError>>,
    kept: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl LeaseHome for FailsOnce {
    async fn renewal(&self, _: &EntityId) -> Result<Option<(String, Timestamp)>, MemoryError> {
        Ok(None)
    }

    async fn keep(&self, _: &EntityId, _: &str) -> Result<Timestamp, MemoryError> {
        if let Some(failed) = self.failure.lock().expect("the failure").take() {
            return Err(failed);
        }
        self.kept.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Timestamp::now())
    }

    async fn keep_in_place(
        &self,
        role: &EntityId,
        _: &EntityId,
        moment: &str,
        _: Option<&str>,
    ) -> Result<Timestamp, MemoryError> {
        self.keep(role, moment).await
    }

    async fn clear(&self, _: &EntityId) -> Result<(), MemoryError> {
        Ok(())
    }
}

/// How many renewals are kept when one run holds two roles and the first one fails as `failure`.
async fn kept_after(failure: MemoryError) -> usize {
    let (jojobot, served) = handler_staged();
    ensure(&jojobot, "bot:gamma").await;
    let mut sid = None;
    for role in ["alpha", "sigma"] {
        let mut start = json!({"bot": "gamma", "claim": role});
        if let Some(sid) = &sid {
            start["sid"] = json!(sid);
        }
        let answer = jojobot.call("start_here", start).await;
        let body = json_of(&answer.expect("the start answers"));
        assert_eq!(body["session"]["claim"]["status"], "taken", "{body}");
        sid = body["session"]["sid"].as_str().map(str::to_string).or(sid);
    }
    let caller = jojobot.caller(sid.as_deref()).expect("the key is read");
    let caller = caller.expect("the key names a run");
    let home = std::sync::Arc::new(FailsOnce::default());
    *home.failure.lock().expect("the failure") = Some(failure);
    let writes = served.writes.clone().with_lease_home(home.clone());
    let jojobot = jojobot.with_writes(writes);
    let later = Timestamp::now() + jiff::SignedDuration::from_mins(10);
    jojobot
        .renew_role_claims(&caller.bot, caller.sid.as_str(), later)
        .await;
    home.kept.load(std::sync::atomic::Ordering::SeqCst)
}

#[tokio::test]
async fn k7_a_renewal_that_fails_leaves_the_other_roles_renewed() {
    assert_eq!(kept_after(MemoryError::Store("down".into())).await, 1);
}

#[tokio::test]
async fn k8_a_renewal_that_collides_is_tried_again() {
    assert_eq!(kept_after(MemoryError::Conflict).await, 2);
}
