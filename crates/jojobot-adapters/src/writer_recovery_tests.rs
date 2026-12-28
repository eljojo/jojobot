//! Accepted writes finish publication even when their caller stops waiting.

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::actor::Actor;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::mailbox::TakenBy;
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

use crate::fold_dropped_tests::HeldAfterCommit;
use crate::testing::log_harness::LogHarness;

/// A world with one bot in it, whose writer a lesson owns: its commit landed, and the store has
/// not answered yet.
struct Pending {
    world: LogHarness,
    store: Arc<HeldAfterCommit>,
    lesson: tokio::task::JoinHandle<usize>,
    /// How many jobs the writer had taken with the lesson's.
    jobs: u64,
}

fn alpha() -> EntityId {
    EntityId("bot:alpha".into())
}

async fn pending() -> Pending {
    let store = HeldAfterCommit::over(Arc::new(InMemoryLog::default()));
    let world = LogHarness::bare_over_store(store.clone()).await;
    pending_over(world, store).await
}

async fn pending_over(world: LogHarness, store: Arc<HeldAfterCommit>) -> Pending {
    let made = NewEntity::new(alpha(), "Alpha", "fixture");
    let made = world.writes.add_entity(made).await.unwrap();
    made.written().unwrap();
    store.hold_the_next();
    let lessons = world.lessons.clone();
    let tell = async move { lessons.tell("homer", &["claims"]).await.unwrap().len() };
    let lesson = tokio::spawn(tell);
    store.committed.notified().await;
    let jobs = world.writer().submitted_jobs();
    Pending {
        world,
        store,
        lesson,
        jobs,
    }
}

/// Opening a held box with no new messages moves nothing. The read keeps its fast path while
/// another write still awaits the answer of its commit.
#[tokio::test]
async fn writer_recovery_a_known_mailbox_read_passes_a_pending_write() {
    let pending = pending().await;
    let mail = pending.world.mail.clone();
    let read = mail
        .writes
        .mail(Actor::System("jojobot".into()), None, move |post, at| {
            post.read_all(&alpha(), TakenBy::Reading, at)
        });
    tokio::pin!(read);
    std::future::poll_fn(|cx| {
        assert!(
            matches!(read.as_mut().poll(cx), std::task::Poll::Ready(Ok(delivery)) if delivery.messages.is_empty()),
            "a held mailbox read queued behind an unrelated write"
        );
        std::task::Poll::Ready(())
    })
    .await;
    let jobs = pending.world.writer().submitted_jobs();
    assert_eq!(jobs, pending.jobs, "the read submitted a write");
    pending.store.release.notify_one();
    assert_eq!(pending.lesson.await.expect("the lesson is told"), 1);
}

/// What a run was told is asked on every answer, so it is read from the memory and waits for no
/// write. A lesson whose commit is not answered yet is not told.
#[tokio::test]
async fn writer_recovery_a_read_of_what_a_run_was_told_passes_a_pending_write() {
    let store = HeldAfterCommit::over(Arc::new(InMemoryLog::default()));
    let world = LogHarness::bare_over_store(store.clone()).await;
    let lessons = world.lessons.clone();
    lessons.tell("marge", &["claims"]).await.unwrap();
    let pending = pending_over(world, store).await;

    let told = |run| lessons.told(run, "claims").unwrap();
    assert_eq!(["marge", "homer", "lisa"].map(told), [true, false, false]);

    let jobs = pending.world.writer().submitted_jobs();
    assert_eq!(jobs, pending.jobs, "the read submitted a write");
    pending.store.release.notify_one();
    assert_eq!(pending.lesson.await.expect("the lesson is told"), 1);
    assert!(told("homer"), "its commit was answered");
}

/// **A write waits for the one before it to publish**, whichever family each writes. Polling
/// once makes acceptance deterministic, without a timer or a scheduler race that decides whether
/// the later write got a turn.
async fn waits_behind<T>(pending: Pending, write: impl Future<Output = T>) -> T {
    tokio::pin!(write);
    std::future::poll_fn(|cx| {
        assert!(
            write.as_mut().poll(cx).is_pending(),
            "a write passed the writer that owns the commit"
        );
        std::task::Poll::Ready(())
    })
    .await;
    let jobs = pending.world.writer().submitted_jobs();
    assert_eq!(jobs, pending.jobs + 1, "the write took no turn");
    pending.store.release.notify_one();
    let written = write.await;
    assert_eq!(pending.lesson.await.expect("the lesson is told"), 1);
    written
}

#[tokio::test]
async fn writer_recovery_a_memory_write_waits_for_a_lesson() {
    let pending = pending().await;
    let writes = pending.world.writes.clone();
    let kettle = NewEntity::new(EntityId("thing:kettle".into()), "Kettle", "fixture");
    let made = waits_behind(pending, writes.add_entity(kettle)).await;
    made.expect("memory write").written().expect("not blocked");
}

#[tokio::test]
async fn writer_recovery_a_post_waits_for_a_lesson() {
    let pending = pending().await;
    let mail = pending.world.mail.clone();
    let new = build_new_message(alpha(), "a body", "jojobot", Timestamp::UNIX_EPOCH);
    waits_behind(pending, mail.leave(new)).await;
}

/// A write that panics fails its own caller and no other. The queue lives in one
/// task, so a panic that ended it would fail every later write on every rail.
#[tokio::test]
async fn a_panicking_write_fails_only_its_own_caller() {
    let writer = crate::writer::Writer::default();
    let doomed = writer.clone();
    let panicked = tokio::spawn(async move {
        doomed
            .run(async {
                panic!("a write that panics");
            })
            .await
    })
    .await;
    assert!(panicked.is_err(), "the caller of the panicking write fails");
    let next = tokio::spawn({
        let writer = writer.clone();
        async move { writer.run(async { 7 }).await }
    })
    .await;
    assert_eq!(
        next.expect("a later write is accepted and answered"),
        7,
        "the writer still serves after one write panicked"
    );
}
