//! **Every write verb of the teaching fold, dropped after the store committed,
//! leaves the next read correct (decision log 292, rule 498).** The memory verbs are held over
//! the log in `testing/log_cancel_twins.rs`.
//!
//! The writer owns each accepted write through publication. These cases end
//! the caller's wait after the store commits, then release the store's answer
//! and drain the writer before comparing every held read with the source.
//! Bypassing ownership cuts publication and makes the corresponding row fail.
//!
//! The same tables run over the real store (see the end of this file), where
//! the commit is a real one and a slow write must not be cut off before it lands.
//!
//! Each row starts with a published image and proves that the store changed;
//! a call that wrote nothing cannot pass for a cancelled write.

use std::future::Future;
use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::session::Sid;
use jojobot_domain::teaching::Teachings;

/// **Drops a call once it has committed and hung.** `hung` resolves when the
/// wrapper in front of the store has let the store commit and stopped answering.
/// A timeout in its place would drop a slow store's write before the commit and
/// prove nothing about the moment after it. Whether the call was dropped: false
/// is a call that ended on its own, which no verb under test may do.
async fn dropped_once_hung<T>(
    hung: impl Future<Output = ()>,
    call: impl Future<Output = T>,
) -> bool {
    cancelled_after_commit(hung, call).await.is_err()
}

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

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_790_000_000 + second).expect("a valid instant")
}

// ── teachings ────────────────────────────────────────────────────────────────

struct AfterTeachingAppend {
    log: Arc<dyn jojobot_domain::log::LogStore>,
    armed: std::sync::atomic::AtomicBool,
    committed: tokio::sync::Notify,
    release: tokio::sync::Notify,
    reads: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl jojobot_domain::log::LogStore for AfterTeachingAppend {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.log.validity().await
    }
    async fn append(
        &self,
        head: jojobot_domain::log::Position,
        batch: &jojobot_domain::log::SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        let answer = self.log.append(head, batch).await?;
        if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            assert!(matches!(answer, jojobot_domain::log::Append::Committed(_)));
            self.committed.notify_one();
            self.release.notified().await;
        }
        Ok(answer)
    }
    async fn read_from(
        &self,
        position: jojobot_domain::log::Position,
        bound: usize,
    ) -> Result<Vec<jojobot_domain::log::SealedBatch>, jojobot_domain::log::LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.read_from(position, bound).await
    }
    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        self.log.load_snapshot().await
    }
    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.log.store_snapshot(snapshot).await
    }
}

/// Contact and clear both finish publication after the caller stops waiting.
#[tokio::test]
async fn a_teaching_write_dropped_after_the_store_committed_leaves_the_ledger_correct() {
    every_teaching_write_dropped(
        Arc::new(jojobot_domain::log::testing::InMemoryLog::default()),
        crate::writer::Writer::default(),
    )
    .await;
}

async fn every_teaching_write_dropped(
    log: Arc<dyn jojobot_domain::log::LogStore>,
    writer: crate::writer::Writer,
) {
    use crate::teaching_log::LoggedTeachings;
    use std::sync::atomic::Ordering;
    let store = Arc::new(AfterTeachingAppend {
        log: log.clone(),
        armed: false.into(),
        committed: Default::default(),
        release: Default::default(),
        reads: 0.into(),
    });
    let folded = LoggedTeachings::open(store.clone(), &[])
        .await
        .unwrap()
        .with_writer(writer.clone());
    let sid = Sid("s001".into());
    let other = Sid("s002".into());
    store.armed.store(true, Ordering::SeqCst);
    let cancelled = dropped_once_hung(
        store.committed.notified(),
        folded.first_contact(&sid, "claims", at(1)),
    )
    .await;
    assert!(cancelled, "first_contact: the call is cancelled");
    store.release.notify_one();
    writer.drain().await;
    let replay = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    assert_eq!(
        replay.taught().await.unwrap(),
        Some(vec![(sid.clone(), "claims".to_string())])
    );
    store.reads.store(0, Ordering::SeqCst);
    assert!(!folded.first_contact(&sid, "claims", at(2)).await.unwrap());
    assert_eq!(
        store.reads.load(Ordering::SeqCst),
        0,
        "a known contact read the log again"
    );
    assert!(folded.first_contact(&other, "claims", at(3)).await.unwrap());
    store.armed.store(true, Ordering::SeqCst);
    let cancelled = dropped_once_hung(store.committed.notified(), folded.forget(&sid)).await;
    assert!(cancelled, "forget: the call is cancelled");
    store.release.notify_one();
    writer.drain().await;
    let replay = LoggedTeachings::open(log, &[]).await.unwrap();
    assert_eq!(
        replay.taught().await.unwrap(),
        Some(vec![(other, "claims".to_string())])
    );
    assert!(folded.first_contact(&sid, "claims", at(4)).await.unwrap());
}

// ── over the real store ──────────────────────────────────────────────────────

/// **The same tables, over the store production runs.** The wrapper commits in
/// the real store and then hangs, so the drop falls after a real commit. The
/// guard sits above the store, and these cases hold that to the store's own
/// answers rather than to a fake's.
mod over_the_real_store {
    use super::*;
    use crate::dolt::tests::free_port;
    use crate::dolt::{Dolt, migrate};
    use crate::testing::{Scratch, migrated_database};

    /// A store of its own, migrated and seeded with the shipped kinds.
    async fn database(server: &Dolt, what: &str) -> sqlx::MySqlPool {
        let pool = migrated_database(server, what)
            .await
            .expect("a database of its own");
        migrate::run(&pool).await.expect("the schema");
        pool
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_teaching_write_dropped_after_the_real_store_committed_leaves_the_ledger_correct() {
        let scratch = Scratch::new("dropped-teachings");
        let mut server = Dolt::start(&scratch.0, free_port())
            .await
            .expect("the store comes up");
        let pool = database(&server, "dropped_teachings").await;
        let writer = crate::writer::Writer::default();
        let log = crate::writer_log::WriterLog::open(pool, writer.clone())
            .await
            .unwrap();
        every_teaching_write_dropped(Arc::new(log), writer).await;
        server.stop().await;
    }
}
