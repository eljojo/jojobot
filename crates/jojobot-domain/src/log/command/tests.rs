use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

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
