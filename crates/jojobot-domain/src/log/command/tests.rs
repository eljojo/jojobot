use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::actor::Actor;

#[tokio::test]
async fn a_call_enters_the_writer_queue_once_and_answers_from_it() {
    let entered = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&entered);
    let queue: Serial = Arc::new(move |work| {
        count.fetch_add(1, Ordering::SeqCst);
        work
    });
    assert_eq!(serially(Some(&queue), async { 7 }).await, 7);
    assert_eq!(entered.load(Ordering::SeqCst), 1);
    assert_eq!(serially(None, async { 8 }).await, 8);
    assert_eq!(entered.load(Ordering::SeqCst), 1, "no queue, no entry");
}

#[tokio::test]
async fn a_call_outside_a_request_files_every_payload_under_the_engine() {
    let at: Timestamp = "2026-12-02T08:00:00Z".parse().unwrap();
    let (events, reservation) = enveloped(vec!["a", "b"], Some("run-1".into()), at);
    assert!(reservation.is_none());
    let payloads: Vec<_> = events.iter().map(|event| event.payload).collect();
    assert_eq!(payloads, ["a", "b"]);
    for event in events {
        assert_eq!(event.actor, Some(Actor::System("jojobot".into())));
        assert_eq!(event.run, Some(RunId("run-1".into())));
        assert_eq!(event.written_at, Some(at));
        assert_eq!((event.request, event.part), (None, None));
    }
}
