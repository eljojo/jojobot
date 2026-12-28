//! What the writer owes its subscribers: each write's changes once, in the order
//! the State recorded them, after the commit, whatever happens to the caller, and
//! one job at a time.

use jojobot_domain::testing::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::mailbox::NewMessage;
use jojobot_domain::memory::EntityId;
use tokio::sync::Notify;

use super::Writer;
use super::publish::{Change, Subscriber};

/// Keeps every batch it was handed, one entry per delivery.
#[derive(Default)]
struct Batches(Mutex<Vec<Vec<Change>>>);

#[async_trait]
impl Subscriber for Batches {
    async fn changed(&self, changes: &[Change]) {
        self.0.lock().expect("batches").push(changes.to_vec());
    }
}

fn a_post(to: &str) -> NewMessage {
    build_new_message(
        EntityId(to.into()),
        "a body",
        "jojobot",
        Timestamp::UNIX_EPOCH,
    )
}

/// Where each batch of each delivery ends in the log.
fn ends(deliveries: &[Vec<Change>]) -> Vec<Vec<u64>> {
    let end = |change: &Change| match change {
        Change::Appended(batch) => batch.range.last.0,
        other => panic!("not an appended batch: {other:?}"),
    };
    deliveries
        .iter()
        .map(|changes| changes.iter().map(end).collect())
        .collect()
}

fn change(position: u64) -> Change {
    let range = jojobot_domain::log::Range {
        first: jojobot_domain::log::Position(position),
        last: jojobot_domain::log::Position(position),
    };
    Change::Appended(Arc::new(crate::replica::StoredBatch::committed(
        range,
        Vec::new(),
        false,
    )))
}

/// Each committed mail command publishes its applied range once. A command
/// that changes no State publishes nothing.
#[tokio::test]
async fn a_mail_write_is_delivered_once_as_its_applied_range() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let owner = EntityId("bot:epsilon".into());
    world
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            owner.clone(),
            "Epsilon",
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let writer = world.writer();
    let seen = Arc::new(Batches::default());
    writer.subscribe_borrowed(Arc::downgrade(&seen) as _);
    for body in ["first", "second"] {
        let mut message = a_post("bot:epsilon");
        message.body = body.into();
        world.mail.leave(message).await;
    }
    writer.drain().await;
    {
        let batches = seen.0.lock().unwrap();
        assert_eq!(batches.len(), 2);
        // Beside its batch a command may say that no thing changed.
        let applied: Vec<Vec<Change>> = batches
            .iter()
            .map(|changes| {
                changes
                    .iter()
                    .filter(|change| match change {
                        Change::Appended(_) => true,
                        Change::Things {
                            touched,
                            names_changed,
                        } => {
                            assert!(touched.is_empty() && !names_changed, "{change:?}");
                            false
                        }
                    })
                    .cloned()
                    .collect()
            })
            .collect();
        assert!(applied.iter().all(|changes| changes.len() == 1));
        assert_ne!(ends(&applied[..1]), ends(&applied[1..2]));
    }
    writer.drain().await;
    assert_eq!(
        seen.0.lock().unwrap().len(),
        2,
        "a blocked command publishes nothing"
    );
}

/// **An accepted write is published after the caller stops waiting.** The work
/// holds at a gate, the caller is dropped, and the gate opens: the subscriber still
/// gets the change. Paired with the delivery above, where the caller waits.
#[tokio::test]
async fn a_write_whose_caller_stopped_waiting_is_still_published() {
    let writer = Writer::default();
    let seen = Arc::new(Batches::default());
    writer.subscribe_borrowed(Arc::downgrade(&seen) as _);
    let reached = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());

    let caller = tokio::spawn({
        let (writer, reached, gate) = (writer.clone(), reached.clone(), gate.clone());
        async move {
            let inner = writer.clone();
            writer
                .run(async move {
                    reached.notify_one();
                    gate.notified().await;
                    inner.publish(change(7));
                })
                .await;
        }
    });
    reached.notified().await;
    caller.abort();
    assert!(
        caller
            .await
            .expect_err("the caller was dropped")
            .is_cancelled()
    );
    gate.notify_one();
    writer.drain().await;

    assert_eq!(
        ends(&seen.0.lock().expect("batches")),
        vec![vec![7]],
        "the write finished and was published without its caller"
    );
}

struct Panicking(AtomicBool);

#[async_trait]
impl Subscriber for Panicking {
    async fn changed(&self, _: &[Change]) {
        if self.0.swap(false, Ordering::SeqCst) {
            panic!("a subscriber failed");
        }
    }
}

/// **A subscriber that panics is loud and not fatal to the writer, and it does
/// not turn a committed write into a failure.** The write has committed by then,
/// so its caller is answered with what the write returned: an obedient caller
/// that is told a stored write failed writes it twice. The panic is counted, the
/// subscribers after the panicking one are still told, and the next write is
/// served.
#[tokio::test]
async fn a_subscriber_panic_leaves_the_committed_write_answered_and_is_counted() {
    let writer = Writer::default();
    let panicking = Arc::new(Panicking(AtomicBool::new(true)));
    let seen = Arc::new(Batches::default());
    writer.subscribe_borrowed(Arc::downgrade(&panicking) as _);
    writer.subscribe_borrowed(Arc::downgrade(&seen) as _);
    let committed = Arc::new(AtomicBool::new(false));

    let answered = tokio::spawn({
        let (writer, committed) = (writer.clone(), committed.clone());
        async move {
            let inner = writer.clone();
            writer
                .run(async move {
                    committed.store(true, Ordering::SeqCst);
                    inner.publish(change(1));
                    "stored"
                })
                .await
        }
    })
    .await;
    assert_eq!(
        answered.expect("the caller of a committed write is not unwound"),
        "stored",
        "the caller is answered with what the write returned"
    );
    assert!(
        committed.load(Ordering::SeqCst),
        "the write itself had committed"
    );
    assert_eq!(writer.subscriber_panics(), 1, "the panic is counted");

    let inner = writer.clone();
    writer.run(async move { inner.publish(change(2)) }).await;
    assert_eq!(
        ends(&seen.0.lock().expect("batches")),
        vec![vec![1], vec![2]],
        "a subscriber after the panicking one was told both writes, and the writer served the next write"
    );
}

/// **A job that panics after it recorded and before its delivery loses nothing.**
/// What it recorded is delivered with the next job's changes, first.
#[tokio::test]
async fn a_change_recorded_by_a_job_that_panicked_rides_out_with_the_next_delivery() {
    let writer = Writer::default();
    let seen = Arc::new(Batches::default());
    writer.subscribe_borrowed(Arc::downgrade(&seen) as _);

    let inner = writer.clone();
    let failed = tokio::spawn({
        let writer = writer.clone();
        async move {
            writer
                .run(async move {
                    inner.publish(change(1));
                    panic!("the job failed after it recorded");
                })
                .await
        }
    })
    .await;
    assert!(failed.is_err(), "the caller is told the job failed");
    assert!(
        seen.0.lock().expect("batches").is_empty(),
        "nothing delivered yet"
    );

    let inner = writer.clone();
    writer.run(async move { inner.publish(change(2)) }).await;
    assert_eq!(ends(&seen.0.lock().expect("batches")), vec![vec![1, 2]]);
}

/// **The writer runs one job at a time.** The index counts changes as a run
/// `first..=last` and depends on it. Two jobs are submitted while the first holds
/// at a gate; the second must not start until the first has ended.
#[tokio::test]
async fn two_submitted_jobs_never_run_at_the_same_time() {
    let writer = Writer::default();
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let first_in = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());

    let job = |hold: Option<(Arc<Notify>, Arc<Notify>)>| {
        let (running, most) = (running.clone(), most.clone());
        async move {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            if let Some((entered, gate)) = hold {
                entered.notify_one();
                gate.notified().await;
            }
            tokio::task::yield_now().await;
            running.fetch_sub(1, Ordering::SeqCst);
        }
    };
    let first = tokio::spawn({
        let writer = writer.clone();
        let work = job(Some((first_in.clone(), gate.clone())));
        async move { writer.run(work).await }
    });
    first_in.notified().await;
    let second = tokio::spawn({
        let writer = writer.clone();
        let work = job(None);
        async move { writer.run(work).await }
    });
    while writer.submitted_jobs() < 2 {
        tokio::task::yield_now().await;
    }
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    gate.notify_one();
    first.await.expect("first job");
    second.await.expect("second job");

    assert_eq!(
        most.load(Ordering::SeqCst),
        1,
        "two jobs were in flight together"
    );
}

/// Logs when a delivery starts and ends, and suspends between the two for
/// several polls, where the index's own subscriber suspends on its re-reads.
struct Suspending(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Subscriber for Suspending {
    async fn changed(&self, changes: &[Change]) {
        let Some(Change::Appended(batch)) = changes.first() else {
            return;
        };
        let n = batch.range.last.0;
        self.0.lock().expect("log").push(format!("start {n}"));
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        self.0.lock().expect("log").push(format!("end {n}"));
    }
}

/// **A delivery that suspends still ends before its caller is answered and before
/// the next job starts.** The first job publishes and returns; the second is
/// submitted while the first delivery is suspended. The log must read the whole
/// first delivery, then the second job, then the second delivery, and the first
/// caller must see its delivery ended when `run` returns.
#[tokio::test]
async fn a_delivery_that_suspends_ends_before_the_caller_is_answered_and_the_next_job_starts() {
    let writer = Writer::default();
    let log = Arc::new(Mutex::new(Vec::new()));
    // The writer holds a subscriber weakly, so the case keeps it alive.
    let suspending = Arc::new(Suspending(log.clone()));
    writer.subscribe_borrowed(Arc::downgrade(&suspending) as _);

    let first = tokio::spawn({
        let (writer, log) = (writer.clone(), log.clone());
        async move {
            let inner = writer.clone();
            writer.run(async move { inner.publish(change(1)) }).await;
            log.lock().expect("log").clone()
        }
    });
    while writer.submitted_jobs() < 1 {
        tokio::task::yield_now().await;
    }
    let second = tokio::spawn({
        let (writer, log) = (writer.clone(), log.clone());
        async move {
            let inner = writer.clone();
            writer
                .run(async move {
                    log.lock().expect("log").push("job 2".into());
                    inner.publish(change(2));
                })
                .await;
        }
    });
    let seen_by_first_caller = first.await.expect("first job");
    second.await.expect("second job");

    assert_eq!(
        seen_by_first_caller[..2],
        ["start 1", "end 1"],
        "the first caller was answered before its delivery ended"
    );
    assert_eq!(
        *log.lock().expect("log"),
        ["start 1", "end 1", "job 2", "start 2", "end 2"],
        "the second job started, or its delivery began, inside the first delivery"
    );
}
