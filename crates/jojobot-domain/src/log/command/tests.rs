use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::projection::{Member, Memory, Work};
use super::*;

#[derive(Default)]
struct Counts(AtomicUsize);

#[async_trait::async_trait]
impl Keeper for Counts {
    fn now(&self) -> Arc<Memory> {
        Arc::default()
    }
    fn queued(&self, work: Work) -> Work {
        self.0.fetch_add(1, Ordering::SeqCst);
        work
    }
    async fn submit(
        &self,
        _: Vec<Member>,
        _: jiff::Timestamp,
    ) -> Result<(), super::super::LogError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_call_enters_the_writer_queue_once_and_answers_from_it() {
    let queue = Counts::default();
    assert_eq!(queued(&queue, async { 7 }).await, 7);
    assert_eq!(queue.0.load(Ordering::SeqCst), 1);
}
