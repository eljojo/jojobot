//! **The generation of a bot request is numbered by the one writer**, inside its
//! queue, so no route needs a lock of its own to write a request's spec. A case
//! queues a spec write ahead of the route's work and holds the request's
//! placement lock from outside: the route lands without waiting, and its number
//! is one past the number the queued write took.

use super::*;
use crate::harness::*;
use crate::memory::testing::{capture_args, capture_ok, ensure};
use std::time::Duration;

const REQUEST: &str = "bot-request:theta";

/// A request whose spec bot:otto may write: lisa is the target and reports to
/// otto. It holds a first spec, so it has a generation.
async fn a_request_otto_manages(jojobot: &Jojobot) {
    for handle in ["bot:otto", "bot:lisa", REQUEST] {
        ensure(jojobot, handle).await;
    }
    jojobot
        .writes
        .capture(jojobot_domain::memory::NewFact {
            fields: [("reports_to".to_string(), "bot:otto".to_string())].into(),
            sets: ["reports_to".to_string()].into(),
            ..jojobot_domain::memory::NewFact::about(
                EntityId::person("bot:lisa"),
                "reports to otto",
                jiff::civil::date(2026, 10, 1),
            )
        })
        .await
        .expect("the chart is placed");
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("target_bot".to_string(), "bot:lisa".to_string()),
                    ("desired".to_string(), "running".to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args(REQUEST, "the first spec")
        },
    )
    .await;
}

async fn generation_of(jojobot: &Jojobot, request: &str) -> String {
    // A request not yet made has no fields to read, and no generation.
    jojobot
        .reads
        .fields(&EntityId::person(request))
        .await
        .ok()
        .and_then(|fields| fields.get("generation").cloned())
        .unwrap_or_default()
}

async fn history_of(jojobot: &Jojobot, request: &str) -> Vec<String> {
    jojobot
        .reads
        .history(&EntityId::person(request), "generation")
        .await
        .expect("the history reads")
        .into_iter()
        .filter_map(|write| write.value)
        .collect()
}

/// A world that holds [`a_request_otto_manages`], and a second handler over it
/// whose first write finds `desired = paused` queued ahead of it.
async fn a_request_with_a_spec_queued_ahead() -> Jojobot {
    let world = Served::plain();
    let setting_up = handler_on(&world);
    writing_as(&setting_up);
    a_request_otto_manages(&setting_up).await;
    let racing = world.racing_a_write_ahead_in_the_queue(REQUEST, &[("desired", "paused")]);
    let raced = handler_on(&racing);
    writing_as(&raced);
    raced
}

/// **Run a route while the request's placement lock is held from outside** and
/// require it to land: the number is the writer's, so the route takes no lock.
async fn lands_while_the_lock_is_held<F>(jojobot: &Jojobot, request: &str, route: F)
where
    F: std::future::Future,
{
    let _held = jojobot
        .hold_placing(&EntityId::person(request))
        .await
        .expect("the lock is free");
    tokio::time::timeout(Duration::from_secs(5), route)
        .await
        .expect("the route lands without the request's lock");
}

fn args<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> T {
    serde_json::from_value(body).expect("the arguments of the route")
}

#[tokio::test]
async fn a_capture_of_a_spec_is_numbered_after_a_write_queued_ahead() {
    let jojobot = a_request_with_a_spec_queued_ahead().await;
    lands_while_the_lock_is_held(
        &jojobot,
        REQUEST,
        jojobot.capture(Parameters(CaptureArgs {
            sets: Some(
                [("desired".to_string(), "stopped".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args(REQUEST, "stop it")
        })),
    )
    .await;
    assert_eq!(history_of(&jojobot, REQUEST).await, ["1", "2", "3"]);
}

/// **A served capture of a bot request's spec is numbered once, by the seam.** The verb
/// sends no number: the seam numbers the batch that writes the spec, and refuses a number a
/// caller sends. Each capture that changes the spec writes one generation, one past the
/// last, so the history of the key reads 1 and then 2 and holds no number twice.
#[tokio::test]
async fn a_served_capture_of_a_requests_spec_is_numbered_once_by_the_seam() {
    let jojobot = handler();
    writing_as(&jojobot);
    let written = |jojobot: &Jojobot| {
        let reads = jojobot.reads.clone();
        async move {
            reads
                .history(&EntityId::person(REQUEST), "generation")
                .await
                .expect("the history reads")
                .into_iter()
                .filter_map(|write| write.value)
                .collect::<Vec<String>>()
        }
    };

    a_request_otto_manages(&jojobot).await;
    assert_eq!(
        written(&jojobot).await,
        ["1"],
        "the first spec is numbered once"
    );

    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("desired".to_string(), "stopped".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args(REQUEST, "stop it")
        },
    )
    .await;
    assert_eq!(
        written(&jojobot).await,
        ["1", "2"],
        "the next spec is numbered once, one past the last"
    );
}

#[tokio::test]
async fn the_creation_of_a_request_is_numbered_by_the_writer() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    lands_while_the_lock_is_held(
        &jojobot,
        "bot-request:alpha",
        jojobot.add_entity(Parameters(args(serde_json::json!({
            "kind": "bot-request", "handle": "alpha", "name": "Alpha asks",
            "source": "user-named", "sid": TEST_SID,
            "sets": {"target_bot": "bot:lisa", "desired": "running"},
        })))),
    )
    .await;
    assert_eq!(history_of(&jojobot, "bot-request:alpha").await, ["1"]);
}

#[tokio::test]
async fn an_update_of_a_requests_spec_is_numbered_after_a_write_queued_ahead() {
    let jojobot = a_request_with_a_spec_queued_ahead().await;
    lands_while_the_lock_is_held(
        &jojobot,
        REQUEST,
        jojobot.update_entity(Parameters(args(serde_json::json!({
            "handle": REQUEST, "sid": TEST_SID,
            "sets": {"desired": "stopped"},
        })))),
    )
    .await;
    assert_eq!(history_of(&jojobot, REQUEST).await, ["1", "2", "3"]);
}

/// **A claim merged into a request is still reached by the address it had.** The
/// note's own address names the claim after the merge, and the store files it
/// under the request. A spec written through that address takes the next number,
/// as one written through the request's own address does.
async fn a_request_with_a_merged_note(jojobot: &Jojobot, sid: &str) -> String {
    a_request_otto_manages(jojobot).await;
    ensure(jojobot, "topic:tarps").await;
    let claim = capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                [("model".to_string(), "model-b".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("topic:tarps", "a model")
        },
    )
    .await;
    let address = claim["address"].as_str().expect("an address").to_string();
    jojobot
        .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
            request_id: None,
            duplicate: "topic:tarps".into(),
            survivor: REQUEST.into(),
            reason: None,
            recorded_at: None,
            sid: Some(sid.to_string()),
        }))
        .await
        .expect("the merge answers");
    assert_eq!(
        generation_of(jojobot, REQUEST).await,
        "2",
        "the merge named the next generation"
    );
    address
}

#[tokio::test]
async fn taking_back_a_claim_through_its_merged_away_address_carries_the_next_generation() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let address = a_request_with_a_merged_note(&jojobot, &sid).await;
    jojobot
        .retract(Parameters(args(serde_json::json!({
            "address": address, "reason": "written in error", "sid": TEST_SID,
        }))))
        .await
        .expect("the retraction answers");
    let fields = jojobot
        .reads
        .fields(&EntityId::person(REQUEST))
        .await
        .expect("readable");
    assert!(
        !fields.contains_key("model"),
        "the note's model left the request: {fields:?}"
    );
    assert_eq!(
        fields.get("generation").map(String::as_str),
        Some("3"),
        "the spec changed, and the number names it"
    );
}

/// **A served edit of a bot request's spec is numbered once.** The verb sends no number:
/// the batch that writes the spec is numbered when it is admitted or by the seam (each skips
/// a batch the other numbered), so the history of the key reads one number for each write of
/// the spec and holds none twice. This holds "once, never zero, never twice" for the edit;
/// it does not say which of the two numbered it.
#[tokio::test]
async fn a_served_edit_of_a_requests_spec_is_numbered_once() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    let claim = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("desired".to_string(), "stopped".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args(REQUEST, "stop it")
        },
    )
    .await;
    let address = claim["address"].as_str().expect("an address").to_string();

    jojobot
        .update_fact(Parameters(crate::memory::UpdateFactArgs {
            sets: Some(
                [("desired".to_string(), "running".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..crate::memory::testing::update_args(&address)
        }))
        .await
        .expect("the edit answers");

    let written: Vec<String> = jojobot
        .reads
        .history(&EntityId::person(REQUEST), "generation")
        .await
        .expect("the history reads")
        .into_iter()
        .filter_map(|write| write.value)
        .collect();
    assert_eq!(
        written,
        ["1", "2", "3"],
        "the first spec, the capture and the edit are one number each"
    );
}

#[tokio::test]
async fn editing_a_claim_through_its_merged_away_address_carries_the_next_generation() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    let address = a_request_with_a_merged_note(&jojobot, &sid).await;
    jojobot
        .update_fact(Parameters(crate::memory::UpdateFactArgs {
            sets: Some(
                [("model".to_string(), "model-c".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..crate::memory::testing::update_args(&address)
        }))
        .await
        .expect("the edit answers");
    let fields = jojobot
        .reads
        .fields(&EntityId::person(REQUEST))
        .await
        .expect("readable");
    assert_eq!(fields.get("model").map(String::as_str), Some("model-c"));
    assert_eq!(
        fields.get("generation").map(String::as_str),
        Some("3"),
        "the spec changed, and the number names it"
    );
}

/// **Taking back a spec claim writes one generation claim, never two.** The
/// verb sends no number and the store writes the one it works out, so the
/// history of the key grows by one write for the act.
#[tokio::test]
async fn taking_back_a_spec_claim_writes_one_generation_claim() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    let claim = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("desired".to_string(), "stopped".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args(REQUEST, "stop it")
        },
    )
    .await;
    let address = claim["address"].as_str().expect("an address").to_string();
    let writes = || async {
        jojobot
            .reads
            .history(&EntityId::person(REQUEST), "generation")
            .await
            .expect("the history reads")
            .len()
    };
    let before = writes().await;
    jojobot
        .retract(Parameters(args(serde_json::json!({
            "address": address, "reason": "written in error", "sid": TEST_SID,
        }))))
        .await
        .expect("the retraction answers");
    assert_eq!(writes().await, before + 1, "one claim carries the number");
    assert_eq!(generation_of(&jojobot, REQUEST).await, "3");
}
