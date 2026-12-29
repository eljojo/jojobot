//! **A call's bookkeeping never makes its caller wait on the writer.** Counting a call and
//! adding what it served are writes, and every write goes through the one writer, one job
//! at a time. A read that awaited its own count was answered only after every write queued
//! before it.
//!
//! Both go on one ordered lane instead, and the call is answered at once. The lane writes
//! a batch on its timer, at its size limit, or when settled. Reads show the last flush.
//! Resetting a total and shutdown settle the lane, so an answer counted before a reset
//! never lands after it. A read a caller waits on for its answer does not wait.

use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;
use std::time::Duration;

use futures_util::FutureExt;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::claims::turn::{Counted, Turn};
use jojobot_domain::memory::instance::frame_of_state;
use jojobot_domain::usage::{Call, CountDay, Counter};
use tokio::sync::{mpsc, oneshot};

/// The most one batch holds, so a long lane cannot hold the writer for long.
const BATCH: usize = 256;

enum Work {
    Call(Call, CountDay),
    Served {
        run: String,
        chars: u64,
        day: CountDay,
    },
    Settle(oneshot::Sender<()>),
}

pub struct Counting {
    writes: Writes,
    clock: Clock,
    /// Opened by the first count, so assembly needs no executor.
    lane: OnceLock<mpsc::UnboundedSender<Work>>,
}

impl Counting {
    pub fn new(writes: Writes, clock: Clock) -> Self {
        Self {
            writes,
            clock,
            lane: OnceLock::new(),
        }
    }

    fn queue(&self, work: Work) {
        let lane = self.lane.get_or_init(|| {
            let (sender, mut queued) = mpsc::unbounded_channel::<Work>();
            let (writes, clock) = (self.writes.clone(), self.clock);
            tokio::spawn(async move {
                while let Some(first) = queued.recv().await {
                    let mut batch = vec![first];
                    let due = tokio::time::Instant::now() + Duration::from_secs(1);
                    while batch.len() < BATCH && !matches!(batch.last(), Some(Work::Settle(_))) {
                        match tokio::time::timeout_at(due, queued.recv()).await {
                            Ok(Some(next)) => batch.push(next),
                            _ => break,
                        }
                    }
                    // One batch that panics must not stop the lane for every later one.
                    let ran = AssertUnwindSafe(flush(&writes, clock, batch))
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
    fn count_call(&self, call: Call, day: CountDay) {
        self.queue(Work::Call(call, day));
    }

    fn add_served(&self, run: &str, chars: u64, day: CountDay) {
        let run = run.to_string();
        self.queue(Work::Served { run, chars, day });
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

/// Write the counts of one batch as one append, then release the waiters it holds. A count that
/// is refused stops none of the others.
async fn flush(writes: &Writes, clock: Clock, batch: Vec<Work>) {
    let mut settled = Vec::new();
    let mut counts = Vec::new();
    for work in batch {
        match work {
            Work::Settle(done) => settled.push(done),
            count => counts.push(count),
        }
    }
    let count = move |turn: &mut Turn<'_>| {
        let zone = frame_of_state(&turn.now);
        // A backlog may cross midnight; the answer's moment fixes its accounting day.
        let date_of = |when| match when {
            CountDay::Known(day) => day,
            CountDay::Answered(moment) => clock.day_of(moment, &zone),
        };
        for work in counts {
            let counted = match work {
                Work::Call(call, when) => Counted::Call(call, date_of(when)),
                Work::Served { run, chars, day } => Counted::Served {
                    run,
                    chars,
                    day: date_of(day),
                },
                Work::Settle(_) => continue,
            };
            if let Err(error) = turn.count(counted) {
                tracing::warn!(%error, "a count was refused by the sessions State");
            }
        }
        Ok(())
    };
    if let Err(error) = writes
        .keep(Actor::System("jojobot".into()), None, count)
        .await
    {
        tracing::warn!(%error, "a batch of counts was not written");
    }
    for done in settled {
        let _ = done.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::testing::*;
    use jojobot_domain::usage::CallOutcome;
    use std::sync::Arc;

    fn a_call() -> Call {
        Call {
            bot: None,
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
        let counting = Counting::new(world.writes.clone(), Clock::Real);
        let writer = world.writer();
        let release = Arc::new(tokio::sync::Notify::new());
        let before = writer.submitted_jobs();
        let held = tokio::spawn({
            let (writer, release) = (writer.clone(), release.clone());
            async move {
                jojobot_domain::log::projection::Keeper::queued(
                    &writer,
                    Box::pin(async move { release.notified().await }),
                )
                .await
            }
        });
        while writer.submitted_jobs() == before {
            tokio::task::yield_now().await;
        }
        (counting, world, held, release)
    }

    /// Counts remain off the writer until the timer, a barrier, a full batch or shutdown.
    #[tokio::test]
    async fn perf1_counts_batch_until_timer_barrier_capacity_or_shutdown() {
        for trigger in ["timer", "barrier", "capacity", "shutdown"] {
            let world = LogHarness::boot(&Default::default(), &[]).await;
            let counting = Counting::new(world.writes.clone(), Clock::Real);
            tokio::time::pause();
            let before = world.writer().submitted_jobs();
            counting.count_call(a_call(), CountDay::Known(jiff::civil::date(2026, 11, 1)));
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                world.writer().submitted_jobs(),
                before,
                "{trigger}: before flush"
            );
            assert!(counted(&world).is_empty());
            let expected = match trigger {
                "timer" => {
                    // Tokio rounds deadlines up to the next millisecond.
                    tokio::time::advance(Duration::from_millis(1001)).await;
                    1
                }
                "barrier" => {
                    counting.count_call(a_call(), CountDay::Known(jiff::civil::date(2026, 11, 1)));
                    counting.settle().await;
                    2
                }
                "capacity" => {
                    for _ in 1..BATCH {
                        counting
                            .count_call(a_call(), CountDay::Known(jiff::civil::date(2026, 11, 1)));
                    }
                    BATCH as u64
                }
                "shutdown" => {
                    drop(counting);
                    1
                }
                _ => unreachable!(),
            };
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                world.writer().submitted_jobs() - before,
                1,
                "{trigger}: one batch"
            );
            world.writer().drain().await;
            assert_eq!(counted(&world), vec![expected], "{trigger}");
            tokio::time::resume();
        }
    }

    fn counted(world: &LogHarness) -> Vec<u64> {
        world
            .sessions
            .ask(|view| view.sessions.calls().map(|(_, count)| count).collect())
    }

    /// Each counted call as its verb, its day and how many there were.
    fn counted_calls(world: &LogHarness) -> Vec<(String, jiff::civil::Date, u64)> {
        world.sessions.ask(|view| {
            view.sessions
                .calls()
                .map(|((_, day, verb, _), count)| (verb.clone(), *day, count))
                .collect()
        })
    }

    /// **A counted call is answered while a slow write holds the writer, and it is counted
    /// exactly once when the write ends.**
    #[tokio::test]
    async fn a_counted_call_does_not_wait_behind_a_slow_write_and_is_counted_exactly() {
        let (counting, world, held, release) = behind_a_held_write().await;
        tokio::time::timeout(Duration::from_secs(1), async {
            counting.count_call(a_call(), CountDay::Known(jiff::civil::date(2026, 11, 1)))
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
    /// A queued answer retains its instance-local day even when the lane flushes later.
    #[tokio::test]
    async fn latency_counting_keeps_the_answer_day_across_midnight() {
        use jojobot_domain::log::{RunId, sessions::testing::Begin};
        use jojobot_domain::memory::{EntityId, NewEntity};
        let world = LogHarness::boot(&Default::default(), &[]).await;
        let instance = EntityId("topic:instance".into());
        let bot = EntityId("bot:otto".into());
        for (id, name) in [(instance.clone(), "Instance"), (bot.clone(), "Otto")] {
            world
                .writes
                .add_entity(NewEntity::new(id, name, "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let zone = jiff::tz::TimeZone::get("Etc/GMT+5").unwrap();
        let clock = Clock::Real;
        let flushed_on = clock.today_in(&zone);
        let answered_on = flushed_on.yesterday().unwrap();
        let answered_at = answered_on
            .at(23, 59, 59, 0)
            .to_zoned(zone.clone())
            .unwrap()
            .timestamp();
        assert!(
            clock.now() > answered_at,
            "the flush is after the answer's midnight"
        );
        let mut frame = build_new_fact(instance.clone(), "Use the instance frame", answered_on);
        frame.fields.insert("timezone".into(), "Etc/GMT+5".into());
        frame.sets.insert("timezone".into());
        world
            .writes
            .capture(frame)
            .await
            .unwrap()
            .written()
            .unwrap();
        world
            .sessions
            .begin(Begin {
                run: RunId("tsttst".into()),
                bot,
                focus: "working".into(),
                started_at: answered_at,
                timezone: None,
                started_on: None,
                charter_told: None,
            })
            .await;
        let selected = world
            .sessions
            .ask(|view| jojobot_domain::memory::instance::frame_of_state(&view.claims));
        assert_eq!(
            selected.iana_name(),
            Some("Etc/GMT+5"),
            "the actual folded record selects the frame"
        );
        let counting = Counting::new(world.writes.clone(), clock);
        counting.count_call(a_call(), CountDay::Answered(answered_at));
        let mut known = a_call();
        known.verb = "search".into();
        let stated = answered_on.yesterday().unwrap();
        counting.count_call(known, CountDay::Known(stated));
        counting.add_served("tsttst", 17, CountDay::Answered(answered_at));
        counting.settle().await;
        let calls = counted_calls(&world);
        assert_eq!(calls.len(), 2);
        assert!(
            calls.contains(&("recall".into(), answered_on, 1)),
            "{calls:?}"
        );
        assert!(
            calls.contains(&("search".into(), stated, 1)),
            "a known day never changes at flush: {calls:?}"
        );
        let served = world.sessions.of("bot:otto")[0].served_on.clone();
        assert_eq!(served.into_iter().collect::<Vec<_>>(), [(answered_on, 17)]);
    }
    /// A stated day is independent of the lane's clock and of moment conversion.
    #[tokio::test]
    async fn latency_counting_keeps_a_known_day() {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        let counting = Counting::new(world.writes.clone(), Clock::Real);
        counting.count_call(a_call(), CountDay::Known(jiff::civil::date(2000, 1, 1)));
        counting.settle().await;
        let calls = counted_calls(&world);
        assert_eq!(calls, [("recall".into(), jiff::civil::date(2000, 1, 1), 1)]);
    }

    /// **A run of a folded bot acts as the bot that stays, from the fold on.** The counts
    /// of that run are written after the fold, so each of them lands on the survivor,
    /// beside the survivor's own.
    #[tokio::test]
    async fn a_count_still_queued_at_a_fold_lands_on_the_bot_that_stays() {
        use jojobot_domain::log::{RunId, sessions::testing::Begin};
        use jojobot_domain::memory::{EntityId, NewEntity};
        let world = LogHarness::boot(&Default::default(), &[]).await;
        let lisa = EntityId("bot:lisa".into());
        let marge = EntityId("bot:marge".into());
        let now = Clock::Real.now();
        let day = jiff::civil::date(2026, 11, 1);
        for (bot, name, run) in [(&lisa, "Lisa", "tsttst"), (&marge, "Marge", "tstsvr")] {
            world
                .writes
                .add_entity(NewEntity::new(bot.clone(), name, "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
            world
                .sessions
                .begin(Begin {
                    run: RunId(run.into()),
                    bot: bot.clone(),
                    focus: "working".into(),
                    started_at: now,
                    timezone: None,
                    started_on: None,
                    charter_told: None,
                })
                .await;
        }
        let counting = Counting::new(world.writes.clone(), Clock::Real);
        let of = |bot: &EntityId, verb: &str, run: &str| Call {
            bot: Some(bot.clone()),
            verb: verb.into(),
            outcome: CallOutcome::Landed,
            run: Some(run.into()),
        };

        let writer = world.writer();
        let release = Arc::new(tokio::sync::Notify::new());
        let before = writer.submitted_jobs();
        let held = tokio::spawn({
            let (writer, release) = (writer.clone(), release.clone());
            async move {
                jojobot_domain::log::projection::Keeper::queued(
                    &writer,
                    Box::pin(async move { release.notified().await }),
                )
                .await
            }
        });
        while writer.submitted_jobs() == before {
            tokio::task::yield_now().await;
        }
        counting.count_call(of(&lisa, "journal", "tsttst"), CountDay::Known(day));
        let queued = writer.submitted_jobs();
        let fold = tokio::spawn({
            let (writes, lisa, marge) = (world.writes.clone(), lisa.clone(), marge.clone());
            async move { writes.merge(&lisa, &marge, None, day, &marge, None).await }
        });
        while writer.submitted_jobs() == queued {
            tokio::task::yield_now().await;
        }
        counting.count_call(of(&lisa, "recall", "tsttst"), CountDay::Known(day));
        counting.count_call(of(&marge, "search", "tstsvr"), CountDay::Known(day));
        release.notify_one();
        held.await.expect("the held write ends");
        fold.await.expect("the fold runs").expect("the fold lands");
        counting.settle().await;

        let landed: Vec<String> = counted_calls(&world)
            .into_iter()
            .map(|(verb, _, _)| verb)
            .collect();
        assert_eq!(landed, ["journal", "recall", "search"]);
        let counted_for: Vec<bool> = world
            .reads
            .over(|view| {
                let stays = view.claims.resolve(marge.as_str()).cloned();
                let calls = view.sessions.calls();
                calls.map(|((bot, ..), _)| *bot == stays).collect()
            })
            .expect("the runs are read");
        assert_eq!(
            counted_for,
            [true, true, true],
            "each call counts for marge"
        );
    }
}
