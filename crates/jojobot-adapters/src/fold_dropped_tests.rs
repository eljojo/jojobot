//! **A lesson told or forgotten, dropped after the store committed, leaves the next read correct
//! (decision log 292, rule 498).** The memory verbs are held over the log in
//! `testing/log_cancel_twins.rs`.
//!
//! The writer owns each accepted write through publication. These cases end the caller's wait
//! after the store commits, then release the store's answer and drain the writer before they
//! compare the reads with a replay of the log. The same table runs over the real store, where the
//! commit is a real one.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jojobot_domain::log::{
    Append, LogError, LogStore, Position, SealedBatch, ValidatedSnapshot, Validity,
};
use tokio::sync::Notify;

use crate::testing::log_harness::LogHarness;

/// The caller ends at the commit signal; the fixture releases its owned write
/// separately, so cancellation cannot stand in for publication completing.
pub(crate) async fn cancelled_after_commit<T>(
    hung: impl Future<Output = ()>,
    call: impl Future<Output = T>,
) -> Result<T, ()> {
    tokio::select! {
        value = call => Ok(value),
        () = hung => Err(()),
    }
}

/// **A log that holds the answer of one commit** until the case lets it go.
pub(crate) struct HeldAfterCommit {
    log: Arc<dyn LogStore>,
    armed: AtomicBool,
    pub(crate) committed: Notify,
    pub(crate) release: Notify,
}

impl HeldAfterCommit {
    pub(crate) fn over(log: Arc<dyn LogStore>) -> Arc<Self> {
        Arc::new(HeldAfterCommit {
            log,
            armed: false.into(),
            committed: Notify::new(),
            release: Notify::new(),
        })
    }

    pub(crate) fn hold_the_next(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl LogStore for HeldAfterCommit {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.log.validity().await
    }
    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        let answer = self.log.append(head, batch).await?;
        if self.armed.swap(false, Ordering::SeqCst) {
            assert!(matches!(answer, Append::Committed(_)));
            self.committed.notify_one();
            self.release.notified().await;
        }
        Ok(answer)
    }
    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, LogError> {
        self.log.read_from(position, bound).await
    }
    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.log.load_snapshot().await
    }
    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.log.store_snapshot(snapshot).await
    }
}

#[tokio::test]
async fn a_lesson_dropped_after_the_store_committed_leaves_the_reads_correct() {
    let log = jojobot_domain::log::testing::InMemoryLog::default();
    every_lesson_write_dropped(Arc::new(log)).await;
}

async fn every_lesson_write_dropped(log: Arc<dyn LogStore>) {
    let store = HeldAfterCommit::over(log.clone());
    let world = LogHarness::bare_over_store(store.clone()).await;
    let (lessons, writer) = (world.lessons.clone(), world.writer());
    for (known, told) in [(false, true), (true, false)] {
        assert_eq!(lessons.told("homer", "claims").unwrap(), known);
        store.hold_the_next();
        if told {
            // The caller has its answer while the log still holds back its own.
            lessons.tell("homer", &["claims"]).await.expect("told");
            store.committed.notified().await;
        } else {
            let write = lessons.forget("homer");
            let cancelled = cancelled_after_commit(store.committed.notified(), write).await;
            assert!(cancelled.is_err(), "the call ended on its own");
        }
        store.release.notify_one();
        writer.drain().await;
        assert_eq!(lessons.told("homer", "claims").unwrap(), told);
        let replay = LogHarness::bare_over_store(log.clone()).await;
        assert_eq!(replay.lessons.all().unwrap(), lessons.all().unwrap());
    }
}

/// **The same table, over the store production runs.**
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lesson_dropped_after_the_real_store_committed_leaves_the_reads_correct() {
    use crate::dolt::tests::free_port;
    use crate::dolt::{Dolt, migrate};
    use crate::testing::{Scratch, migrated_database};
    let scratch = Scratch::new("dropped-lessons");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "dropped_lessons")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let log = crate::dolt_log::DoltLog::open(pool).await.unwrap();
    every_lesson_write_dropped(Arc::new(log)).await;
    server.stop().await;
}
