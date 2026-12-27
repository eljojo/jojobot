//! **A clear of an older claim leaves the newer claim in charge of the key.** The
//! older claim loses its write and the thing does not move.

use super::testing::{capture_args, capture_ok, ensure, update_args};
use super::*;
use crate::harness::with_args;
use crate::harness::*;
use jojobot_domain::testing::*;
use serde_json::json;

const REQUEST: &str = "bot-request:theta";
/// A thing whose expiry was set twice, March then April; returns the address of the
/// March claim.
async fn two_expiries(jojobot: &Jojobot, thing: &str) -> String {
    ensure(jojobot, thing).await;
    let mut older = capture_args(thing, "Return window runs out 8 Mar 2026.");
    older["sets"] = serde_json::json!(setting("runs_out", "2026-03-08"));
    let older = claim_address(jojobot, older).await;
    let mut newer = capture_args(thing, "Return window now runs out 8 Apr 2026.");
    newer["sets"] = serde_json::json!(setting("runs_out", "2026-04-08"));
    claim_address(jojobot, newer).await;
    older
}

async fn due_on(memory: &Served, thing: &str) -> Option<String> {
    memory
        .reads
        .fields(&EntityId::person(thing))
        .expect("the fields read")
        .get("due_on")
        .cloned()
}

/// **A clear of an older expiry claim leaves the newer claim's due moment.**
#[tokio::test]
async fn a_clear_of_an_older_expiry_claim_keeps_the_due_moment() {
    let (healthy, memory) = handler_staged();
    writing_as(&healthy);
    let older = two_expiries(&healthy, "thing:boots").await;
    assert_eq!(
        due_on(&memory, "thing:boots").await.as_deref(),
        Some("2026-04-08")
    );

    let landed = json_of(
        &healthy
            .call("update_fact", cleared(&older, "runs_out"))
            .await
            .expect("the call answers"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    assert!(
        !carries(&memory, "thing:boots", &older, "runs_out").await,
        "the clear withdrew the older claim's date"
    );
    assert_eq!(
        due_on(&memory, "thing:boots").await.as_deref(),
        Some("2026-04-08"),
        "the newer claim holds the date and the due moment stays"
    );
}

async fn claim_address(jojobot: &Jojobot, args: serde_json::Value) -> String {
    capture_ok(jojobot, args).await["address"]
        .as_str()
        .expect("an address")
        .to_string()
}

fn setting(key: &str, value: &str) -> Option<std::collections::BTreeMap<String, String>> {
    Some([(key.to_string(), value.to_string())].into_iter().collect())
}

fn cleared(address: &str, key: &str) -> serde_json::Value {
    with_args(
        update_args(address),
        json!({"clear_fields": [key.to_string()]}),
    )
}

/// Whether the claim at `address` on `thing` still carries `key`.
async fn carries(world: &Served, thing: &str, address: &str, key: &str) -> bool {
    world
        .reads
        .recall(&EntityId::person(thing))
        .expect("the claims read")
        .into_iter()
        .find(|fact| fact.address().to_string() == address)
        .is_some_and(|fact| fact.fields.contains_key(key))
}

/// **A request whose spec was set twice: a clear of the older claim lands and
/// leaves the generation where it was**, because the newer claim holds the spec.
#[tokio::test]
async fn a_clear_of_an_older_spec_claim_moves_no_generation() {
    let (healthy, memory) = handler_staged();
    writing_as(&healthy);
    for handle in ["bot:otto", "bot:lisa", REQUEST] {
        ensure(&healthy, handle).await;
    }
    healthy
        .writes
        .capture(
            build_new_fact(
                EntityId::person("bot:lisa"),
                "reports to otto",
                jiff::civil::date(2026, 10, 1),
            )
            .with_fields([("reports_to".to_string(), "bot:otto".to_string())].into())
            .with_sets(["reports_to".to_string()].into()),
        )
        .await
        .expect("the chart is placed");
    let mut first = capture_args(REQUEST, "the first spec");
    first["sets"] =
        serde_json::json!({"target_bot": "bot:lisa".to_string(), "desired": "running".to_string()});
    let older = claim_address(&healthy, first).await;
    let mut second = capture_args(REQUEST, "the second spec");
    second["sets"] = serde_json::json!(setting("desired", "stopped"));
    claim_address(&healthy, second).await;
    let fields = || {
        memory
            .reads
            .fields(&EntityId::person(REQUEST))
            .expect("the fields read")
    };
    let before = fields();
    assert_eq!(before.get("desired").map(String::as_str), Some("stopped"));

    let landed = json_of(
        &healthy
            .call("update_fact", cleared(&older, "desired"))
            .await
            .expect("the call answers"),
    );
    assert_ne!(landed["status"], "blocked", "{landed}");
    assert!(
        !carries(&memory, REQUEST, &older, "desired").await,
        "the clear withdrew the older claim's write"
    );
    assert_eq!(
        fields(),
        before,
        "the newer claim holds the spec, so a clear of the older one moves no number"
    );
}
