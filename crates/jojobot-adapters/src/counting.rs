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
use jojobot_domain::log::command::{Log, Prepared};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::{UsageKey, prepare_served, prepare_usage};
use jojobot_domain::log::{ObjectId, RunId};
use jojobot_domain::session::SessionError;
use jojobot_domain::usage::CallKey;
use tokio::sync::{mpsc, oneshot};

/// The most one batch holds, so a long lane cannot hold the writer for long.
const BATCH: usize = 256;

enum Work {
    Count(CallKey),
    Served(String, u64, Date),
    Settle(oneshot::Sender<()>),
}

pub struct Counting {
    log: Log,
    clock: Clock,
    /// Opened by the first count, so assembly needs no executor.
    lane: OnceLock<mpsc::UnboundedSender<Work>>,
}

impl Counting {
    pub fn new(log: Log, clock: Clock) -> Self {
        Self {
            log,
            clock,
            lane: OnceLock::new(),
        }
    }

    /// Count one call; answered at once.
    pub fn count_call(&self, key: CallKey) {
        self.queue(Work::Count(key));
    }

    /// Add what a run's answer served on `day`; answered at once.
    pub fn add_served(&self, run: &str, chars: u64, day: Date) {
        self.queue(Work::Served(run.to_string(), chars, day));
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

    /// Wait until every count queued so far has reached the log.
    pub async fn settle(&self) {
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
async fn flush(log: &Log, clock: Clock, batch: Vec<Work>) {
    let (settled, counts): (Vec<_>, Vec<_>) = batch
        .into_iter()
        .partition(|work| matches!(work, Work::Settle(_)));
    if !counts.is_empty() {
        let written = log
            .execute(None, clock.now(), Member::Sessions, move |view| {
                let mut events = Vec::new();
                for work in &counts {
                    let decided = match work {
                        Work::Count(key) => usage_key(view.claims, key)
                            .and_then(|key| prepare_usage(view.sessions, key, 1)),
                        Work::Served(run, chars, day) => {
                            prepare_served(view.sessions, &RunId(run.clone()), *day, *chars)
                        }
                        Work::Settle(_) => continue,
                    };
                    match decided {
                        Ok(decided) => events.extend(decided.events),
                        Err(error) => {
                            tracing::warn!(%error, "a count was refused by the sessions State")
                        }
                    }
                }
                Ok::<_, SessionError>(Prepared {
                    events,
                    answer: ((), String::new()),
                })
            })
            .await;
        if let Err(error) = written {
            tracing::warn!(%error, "a batch of counts was not written");
        }
    }
    for work in settled {
        if let Work::Settle(done) = work {
            let _ = done.send(());
        }
    }
}

/// The log's key of a call: the bot by its permanent id, the run by its public name.
fn usage_key(
    claims: &jojobot_domain::log::claims::State,
    key: &CallKey,
) -> Result<UsageKey, SessionError> {
    let bot = match &key.bot {
        Some(handle) => Some(
            claims
                .resolve(handle.as_str())
                .cloned()
                .map(|id: ObjectId| id)
                .ok_or_else(|| SessionError::Refused(format!("no bot answers to {handle}")))?,
        ),
        None => None,
    };
    let (outcome, fix_by, code) = key.outcome.tokens();
    let word = |text: &str| (!text.is_empty()).then(|| text.to_string());
    Ok(UsageKey {
        bot,
        run: key.run.clone().map(RunId),
        day: key.day,
        verb: key.verb.clone(),
        outcome: outcome.to_string(),
        fix_by: word(fix_by),
        code: word(code),
    })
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
