//! **A call's bookkeeping never makes its caller wait on the writer.** Counting a call and
//! adding what it served are writes, and every write goes through the one writer, one job
//! at a time. A read that awaited its own count was answered only after every write queued
//! before it.
//!
//! Both go on one ordered lane instead, and the call is answered at once. The lane writes
//! what is queued as one batch. The reads that show a count (and the verb that resets a
//! total) wait for the lane to run dry first, so a count is never read before it lands and
//! an answer counted before a reset never lands after it. A read a caller waits on for its
//! answer does not wait: that is the whole point.

use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;

use futures_util::FutureExt;
use jiff::civil::Date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::sessions::{Counted, Sessions};
use jojobot_domain::usage::{CallKey, Counter};
use tokio::sync::{mpsc, oneshot};

/// The most one batch holds, so a long lane cannot hold the writer for long.
const BATCH: usize = 256;

enum Work {
    Count(Counted),
    Settle(oneshot::Sender<()>),
}

pub struct Counting {
    log: Sessions,
    clock: Clock,
    /// Opened by the first count, so assembly needs no executor.
    lane: OnceLock<mpsc::UnboundedSender<Work>>,
}

impl Counting {
    pub fn new(log: Sessions, clock: Clock) -> Self {
        Self {
            log,
            clock,
            lane: OnceLock::new(),
        }
    }

    fn queue(&self, work: Work) {
        let lane = self.lane.get_or_init(|| {
            let (sender, mut queued) = mpsc::unbounded_channel::<Work>();
            let (log, clock) = (self.log.clone(), self.clock);
            tokio::spawn(async move {
                while let Some(first) = queued.recv().await {
                    let mut batch = vec![first];
                    while batch.len() < BATCH
                        && let Ok(next) = queued.try_recv()
                    {
                        batch.push(next);
                    }
                    // One batch that panics must not stop the lane for every later one.
                    let ran = AssertUnwindSafe(flush(&log, clock, batch))
                        .catch_unwind()
                        .await;
                    if ran.is_err() {
                        tracing::error!("a batch of counts panicked; the lane keeps serving");
                    }
                }
            });
            sender
        });
        // The worker holds the receiver until every sender is gone.
        let _ = lane.send(work);
    }
}

#[async_trait::async_trait]
impl Counter for Counting {
    fn count_call(&self, key: CallKey) {
        self.queue(Work::Count(Counted::Call(key)));
    }

    fn add_served(&self, run: &str, chars: u64, day: Date) {
        let run = run.to_string();
        self.queue(Work::Count(Counted::Served { run, chars, day }));
    }

    /// Wait until every count queued so far has reached the log.
    async fn settle(&self) {
        let Some(lane) = self.lane.get() else {
            return;
        };
        let (done, waiting) = oneshot::channel();
        if lane.send(Work::Settle(done)).is_ok() {
            let _ = waiting.await;
        }
    }
}

/// Write the counts of one batch as one append, then release the waiters it holds.
async fn flush(log: &Sessions, clock: Clock, batch: Vec<Work>) {
    let (mut counts, mut settled) = (Vec::new(), Vec::new());
    for work in batch {
        match work {
            Work::Count(counted) => counts.push(counted),
            Work::Settle(done) => settled.push(done),
        }
    }
    if !counts.is_empty() {
        match log.count(counts, clock.now()).await {
            Ok(refused) => {
                for error in refused {
                    tracing::warn!(%error, "a count was refused by the sessions State");
                }
            }
            Err(error) => tracing::warn!(%error, "a batch of counts was not written"),
        }
    }
    for done in settled {
        let _ = done.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::log::sessions::call_counts;
    use jojobot_domain::usage::CallOutcome;
    use std::sync::Arc;
    use std::time::Duration;

    fn a_call() -> CallKey {
        CallKey {
            bot: None,
            day: jiff::civil::date(2026, 11, 1),
            verb: "recall".into(),
            outcome: CallOutcome::Landed,
            run: None,
        }
    }

    /// The counting lane over a world, and that world's writer with a write held in it
    /// until `release` is notified.
    async fn behind_a_held_write() -> (
        Counting,
        LogHarness,
        tokio::task::JoinHandle<()>,
        Arc<tokio::sync::Notify>,
    ) {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        let counting = Counting::new(world.sessions.clone(), Clock::Real);
        let writer = world.writer();
        let release = Arc::new(tokio::sync::Notify::new());
        let before = writer.submitted_jobs();
        let held = tokio::spawn({
            let (writer, release) = (writer.clone(), release.clone());
            async move { writer.run(async move { release.notified().await }).await }
        });
        while writer.submitted_jobs() == before {
            tokio::task::yield_now().await;
        }
        (counting, world, held, release)
    }

    fn counted(world: &LogHarness) -> Vec<u64> {
        world
            .sessions
            .read(|view| call_counts(view.sessions))
            .expect("the State is lent")
            .expect("the counts read")
            .into_iter()
            .map(|count| count.count)
            .collect()
    }

    /// **A counted call is answered while a slow write holds the writer, and it is counted
    /// exactly once when the write ends.**
    #[tokio::test]
    async fn a_counted_call_does_not_wait_behind_a_slow_write_and_is_counted_exactly() {
        let (counting, world, held, release) = behind_a_held_write().await;
        tokio::time::timeout(Duration::from_secs(1), async {
            counting.count_call(a_call())
        })
        .await
        .expect("counting a call waited for the writer");
        assert_eq!(
            counted(&world),
            Vec::<u64>::new(),
            "it landed behind the hold"
        );

        release.notify_one();
        held.await.expect("the slow write ends");
        counting.settle().await;
        assert_eq!(counted(&world), vec![1]);
    }

    /// **Counts queued together are written as one batch**: three calls, one append.
    #[tokio::test]
    async fn the_counts_queued_behind_a_hold_land_as_one_batch() {
        let (counting, world, held, release) = behind_a_held_write().await;
        let before = world.writer().submitted_jobs();
        for _ in 0..3 {
            counting.count_call(a_call());
        }
        release.notify_one();
        held.await.expect("the slow write ends");
        counting.settle().await;
        assert_eq!(counted(&world), vec![3]);
        assert_eq!(
            world.writer().submitted_jobs() - before,
            1,
            "three counts, one writer job"
        );
    }
}
