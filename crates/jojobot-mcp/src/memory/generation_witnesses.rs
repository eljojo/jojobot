//! **One witness for each route that writes the spec of a bot request**, each
//! reddened by removing that route's lock and by nothing else.
//!
//! A route reads the highest generation ever written, adds one and stores it, so
//! two writes of one request's spec that read at the same moment name two specs
//! with one number. The lock is what stops that. A witness holds the request's
//! lock from outside, starts the route and sees it wait; when the lock is let go
//! the route lands and the generation is the one past the highest. A route whose
//! acquisition is removed runs while the lock is held, and its witness fails.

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

/// **Start a route while the request's lock is held from outside, see it wait,
/// let the lock go and see it land.** The generation is the same while it waits
/// and one past the highest after.
async fn waits_for_the_requests_lock<F>(jojobot: &Jojobot, request: &str, route: F)
where
    F: std::future::Future,
{
    let before: u64 = generation_of(jojobot, request).await.parse().unwrap_or(0);
    let held = jojobot
        .hold_placing(&EntityId::person(request))
        .await
        .expect("the lock is free");
    tokio::pin!(route);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), &mut route)
            .await
            .is_err(),
        "the route ran while the request's lock was held"
    );
    assert_eq!(
        generation_of(jojobot, request).await,
        if before == 0 {
            String::new()
        } else {
            before.to_string()
        },
        "nothing was written while the lock was held"
    );
    drop(held);
    tokio::time::timeout(Duration::from_secs(5), route)
        .await
        .expect("the route lands once the lock is let go");
    assert_eq!(
        generation_of(jojobot, request).await,
        (before + 1).to_string(),
        "the write named the next generation"
    );
}

fn args<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> T {
    serde_json::from_value(body).expect("the arguments of the route")
}

#[tokio::test]
async fn a_capture_of_a_spec_waits_for_the_requests_lock() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    waits_for_the_requests_lock(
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
async fn the_creation_of_a_request_waits_for_the_requests_lock() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    waits_for_the_requests_lock(
        &jojobot,
        "bot-request:alpha",
        jojobot.add_entity(Parameters(args(serde_json::json!({
            "kind": "bot-request", "handle": "alpha", "name": "Alpha asks",
            "source": "user-named", "sid": TEST_SID,
            "sets": {"target_bot": "bot:lisa", "desired": "running"},
        })))),
    )
    .await;
}

#[tokio::test]
async fn an_update_of_a_requests_spec_waits_for_the_requests_lock() {
    let jojobot = handler();
    writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    waits_for_the_requests_lock(
        &jojobot,
        REQUEST,
        jojobot.update_entity(Parameters(args(serde_json::json!({
            "handle": REQUEST, "sid": TEST_SID,
            "sets": {"desired": "stopped"},
        })))),
    )
    .await;
}

/// **A second merge does not read the claims State while the first is between its
/// read and its write.** The first merge is held at the point where it has read the
/// State for the number it makes and has not yet written the claim that carries it. A
/// second merge into the same request is started and given time. If it reached the
/// State now it would read the first merge's effect without its number, and both
/// would name the same generation; the merge takes no lock of the request's, so the
/// store's own order has to keep the second from getting there. It gets there only
/// once the first is released, and then the two numbers differ.
#[tokio::test]
async fn a_second_merge_does_not_read_the_state_while_the_first_is_between_its_read_and_its_write()
{
    use jojobot_domain::memory::testing::MergePause;
    let fake = Arc::new(crate::memory::testing::InMemoryMemory::booted());
    let pause = Arc::new(MergePause::default());
    fake.pausing_merges(pause.clone());
    let jojobot = handler_over(fake.clone());
    let sid = writing_as(&jojobot);
    a_request_otto_manages(&jojobot).await;
    for (note, model) in [("topic:tarps", "model-b"), ("topic:scrapbook", "model-c")] {
        ensure(&jojobot, note).await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some(
                    [("model".to_string(), model.to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args(note, "a model")
            },
        )
        .await;
    }
    let merging = |note: &str| crate::memory::merge_entities::MergeArgs {
        request_id: None,
        duplicate: note.into(),
        survivor: REQUEST.into(),
        reason: None,
        recorded_at: None,
        sid: Some(sid.clone()),
    };
    let first = jojobot.merge_entities(Parameters(merging("topic:tarps")));
    let second = jojobot.merge_entities(Parameters(merging("topic:scrapbook")));
    let watching = async {
        pause.entered.notified().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            pause.entries.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a second merge read the State while the first was between its read and its write"
        );
        pause.release.notify_one();
    };
    let (first, second, ()) = tokio::join!(first, second, watching);
    first.expect("the first merge answers");
    second.expect("the second merge answers");
    let written: Vec<String> = jojobot
        .reads
        .history(&EntityId::person(REQUEST), "generation")
        .await
        .expect("the history reads")
        .into_iter()
        .filter_map(|write| write.value)
        .collect();
    let mut sorted = written.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        written.len(),
        "a generation was written twice: {written:?}"
    );
    assert_eq!(generation_of(&jojobot, REQUEST).await, "3", "{written:?}");
}

/// **A claim merged into a request is still reached by the address it had.** The
/// note's own address names the claim after the merge, and the store files it
/// under the request. A route that tests the address as typed finds a note, not a
/// request, and writes the spec with no number and no lock.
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
