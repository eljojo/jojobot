//! Cases for the third path: one run, from its start to its wrap.

use jiff::Timestamp;
use jojobot_domain::log::claims::lease_home::LeaseHome;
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
    let mail = crate::mailboxes::testing::mail_of(jojobot).all();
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
