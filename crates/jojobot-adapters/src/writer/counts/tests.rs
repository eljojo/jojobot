use super::*;
use jojobot_domain::log::sessions::{Started, prepare_start};
use jojobot_domain::log::{ObjectId, SessionCardId};
use jojobot_domain::session::SessionState;

fn at(n: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_790_000_000 + n).unwrap()
}
fn day() -> Date {
    jiff::civil::date(2026, 11, 1)
}
fn run() -> RunId {
    RunId("abc123".into())
}
fn key() -> UsageKey {
    UsageKey {
        bot: Some(ObjectId("alpha".into())),
        run: Some(run()),
        day: day(),
        verb: "recall".into(),
        outcome: "landed".into(),
        fix_by: None,
        code: None,
    }
}
fn state() -> State {
    let mut state = State::default();
    state.apply(&SessionEvent::SessionsImportCompleted).unwrap();
    let started = prepare_start(
        &state,
        Started {
            run: run(),
            card: SessionCardId("alpha".into()),
            bot: ObjectId("alpha".into()),
            focus: "reading".into(),
            started_at: at(0),
            timezone: None,
            started_on: Some(day()),
        },
    )
    .unwrap();
    apply(&mut state, &started.events).unwrap();
    state
}
fn read(state: &State) -> Result<Prepared<u64>, SessionError> {
    Ok(Prepared {
        events: vec![],
        answer: sessions::session(state, &run())?.served_chars,
    })
}

#[tokio::test]
async fn session_counts_coalesce_in_the_writer_before_any_event_is_emitted() {
    let writer = Writer::default();
    let handle = writer.counts();
    let clone = writer.clone().counts();
    handle.count(key()).unwrap();
    clone.count(key()).unwrap();
    clone.served(run(), day(), 3).unwrap();
    handle.served(run(), day(), 4).unwrap();
    assert_eq!(
        writer.submitted_jobs(),
        0,
        "accounting queues no writer job per call"
    );
    writer
        .run(async move {
            let state = state();
            let before = state.clone();
            let plan = handle.prepare(&state, read).unwrap();
            assert_eq!(
                plan.events,
                vec![
                    SessionEvent::UsageCounted {
                        key: key(),
                        increments: 2
                    },
                    SessionEvent::ServedCounted {
                        run: run(),
                        day: day(),
                        chars: 7
                    }
                ]
            );
            assert_eq!(*plan.answer(), 7);
            assert_eq!(
                state, before,
                "preparation does not publish uncommitted counts"
            );
            let mut applied = state;
            apply(&mut applied, &plan.events).unwrap();
            assert_eq!(plan.committed(), 7);
            assert!(!handle.has_pending());
            assert_eq!(sessions::call_counts(&applied).unwrap()[0].count, 2);
        })
        .await;
}

#[tokio::test]
async fn session_counts_commit_removes_only_its_snapshot_and_drop_keeps_a_retry() {
    let writer = Writer::default();
    let handle = writer.counts();
    handle.served(run(), day(), 3).unwrap();
    assert!(
        handle.prepare(&state(), read).is_err(),
        "prepare belongs to its writer job"
    );
    writer
        .run(async move {
            let mut state = state();
            let first = handle.prepare(&state, read).unwrap();
            assert!(
                handle.prepare(&state, read).is_err(),
                "one reservation at a time"
            );
            handle.served(run(), day(), 4).unwrap();
            drop(first);
            let retry = handle.prepare(&state, read).unwrap();
            assert_eq!(*retry.answer(), 7);
            handle.served(run(), day(), 5).unwrap();
            apply(&mut state, &retry.events).unwrap();
            retry.committed();
            let later = handle.prepare(&state, read).unwrap();
            assert_eq!(
                later.events,
                [SessionEvent::ServedCounted {
                    run: run(),
                    day: day(),
                    chars: 5
                }]
            );
            assert_eq!(*later.answer(), 12);
            handle.served(run(), day(), 1).unwrap();
            later.unknown();
            let next = handle.prepare(&state, read).unwrap();
            assert_eq!(
                next.events,
                [SessionEvent::ServedCounted {
                    run: run(),
                    day: day(),
                    chars: 1
                }],
                "an unknown batch is never counted twice"
            );
        })
        .await;
}

#[tokio::test]
async fn session_counts_prepare_reset_wrap_and_reads_after_pending_counts() {
    let writer = Writer::default();
    let handle = writer.counts();
    handle.served(run(), day(), 7).unwrap();
    writer
        .run(async move {
            let mut state = state();
            let reset = handle
                .prepare(&state, |s| {
                    sessions::prepare_reset_served(s, &run(), &[], at(1))
                })
                .unwrap();
            assert_eq!(*reset.answer(), 7);
            assert!(matches!(
                reset.events.as_slice(),
                [
                    SessionEvent::ServedCounted { chars: 7, .. },
                    SessionEvent::ServedReset {
                        previous_total: 7,
                        ..
                    }
                ]
            ));
            apply(&mut state, &reset.events).unwrap();
            reset.committed();
            assert_eq!(sessions::session(&state, &run()).unwrap().served_chars, 0);
            assert_eq!(sessions::served_days(&state)[0].chars, 7);
            handle.served(run(), day(), 4).unwrap();
            let wrapped = handle
                .prepare(&state, |s| {
                    sessions::prepare_close(s, &run(), SessionState::Wrapped, None, at(2))
                })
                .unwrap();
            assert!(matches!(
                wrapped.events.first(),
                Some(SessionEvent::ServedCounted { chars: 4, .. })
            ));
            apply(&mut state, &wrapped.events).unwrap();
            wrapped.committed();
            assert_eq!(
                sessions::session(&state, &run()).unwrap().state,
                SessionState::Wrapped
            );
            let read = handle.prepare(&state, read).unwrap();
            assert!(read.events.is_empty(), "an empty count read emits nothing");
            assert_eq!(*read.answer(), 4);
            read.committed();
        })
        .await;
}

#[tokio::test]
async fn session_counts_keep_keys_distinct_and_fail_preparation_without_losing_counts() {
    let writer = Writer::default();
    let handle = writer.counts();
    let mut next_day = key();
    next_day.day = day().tomorrow().unwrap();
    let mut refused = key();
    refused.outcome = "refused".into();
    refused.fix_by = Some("caller".into());
    for k in [key(), next_day, refused] {
        handle.count(k).unwrap();
    }
    let mut invalid = key();
    invalid.fix_by = Some("caller".into());
    assert!(handle.count(invalid).is_err());
    handle.served(run(), day(), 0).unwrap();
    writer
        .run(async move {
            assert!(
                handle.prepare(&State::default(), read).is_err(),
                "import gates the emission"
            );
            assert!(handle.has_pending());
            let state = state();
            let plan = handle.prepare(&state, read).unwrap();
            assert_eq!(plan.events.len(), 3);
            assert!(
                plan.events
                    .iter()
                    .all(|e| matches!(e, SessionEvent::UsageCounted { increments: 1, .. }))
            );
            drop(plan);
            assert!(
                handle
                    .prepare::<()>(&state, |_| Err(SessionError::Refused(
                        "refused command".into()
                    )))
                    .is_err()
            );
            let retry = handle.prepare(&state, read).unwrap();
            assert_eq!(retry.events.len(), 3);
            retry.committed();
            assert!(!handle.has_pending());
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn session_counts_idle_tick_is_sixty_seconds_and_shutdown_flushes_the_remainder() {
    assert_eq!(TICK, Duration::from_secs(60));
    let writer = Writer::default();
    let handle = writer.counts();
    let held = Arc::new(Mutex::new(state()));
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (sealed, mut done) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn({
        let (handle, held) = (handle.clone(), held.clone());
        async move {
            handle
                .run(
                    async {
                        let _ = stopped.await;
                    },
                    move |handle| {
                        let (held, sealed) = (held.clone(), sealed.clone());
                        async move {
                            assert!(handle.writer.inside());
                            let mut held = held.lock().unwrap();
                            let plan = handle.prepare(&held, read)?;
                            apply(&mut held, &plan.events)?;
                            sealed.send(plan.committed()).unwrap();
                            Ok(())
                        }
                    },
                )
                .await
                .unwrap();
        }
    });
    tokio::task::yield_now().await;
    handle.served(run(), day(), 7).unwrap();
    tokio::time::advance(Duration::from_secs(59)).await;
    tokio::task::yield_now().await;
    assert!(done.try_recv().is_err());
    assert_eq!(writer.submitted_jobs(), 0);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(done.recv().await, Some(7));
    assert_eq!(writer.submitted_jobs(), 1);
    tokio::time::advance(Duration::from_secs(120)).await;
    tokio::task::yield_now().await;
    assert!(done.try_recv().is_err(), "empty ticks seal no batch");
    handle.served(run(), day(), 3).unwrap();
    stop.send(()).unwrap();
    task.await.unwrap();
    assert_eq!(done.recv().await, Some(10));
    assert!(!handle.has_pending());
    assert_eq!(
        sessions::session(&held.lock().unwrap(), &run())
            .unwrap()
            .served_chars,
        10
    );
}

#[tokio::test(start_paused = true)]
async fn session_counts_final_drain_waits_for_accepted_jobs_with_an_empty_buffer() {
    let writer = Writer::default();
    let handle = writer.counts();
    let held = Arc::new(Mutex::new(state()));
    let (entered, entered_job) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel();
    let accepted = tokio::spawn({
        let (writer, handle) = (writer.clone(), handle.clone());
        async move {
            writer
                .run(async move {
                    entered.send(()).unwrap();
                    released.await.unwrap();
                    handle.served(run(), day(), 7).unwrap();
                })
                .await;
        }
    });
    entered_job.await.unwrap();
    assert!(
        !handle.has_pending(),
        "the accepted job has not added its counts"
    );

    let drain = handle.run(async {}, {
        let held = held.clone();
        move |handle| {
            let held = held.clone();
            async move {
                let mut held = held.lock().unwrap();
                let plan = handle.prepare(&held, read)?;
                apply(&mut held, &plan.events)?;
                plan.committed();
                Ok(())
            }
        }
    });
    tokio::pin!(drain);
    assert!(
        futures_util::poll!(&mut drain).is_pending(),
        "a final drain must wait behind an accepted writer job"
    );
    release.send(()).unwrap();
    accepted.await.unwrap();
    drain.await.unwrap();
    let observed = handle.clone();
    writer
        .finish(async move {
            assert!(!observed.has_pending());
            assert_eq!(
                sessions::session(&held.lock().unwrap(), &run())
                    .unwrap()
                    .served_chars,
                7
            );
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn session_counts_final_drain_closes_admission_before_its_flush() {
    use futures_util::FutureExt;
    use std::panic::AssertUnwindSafe;

    let writer = Writer::default();
    let handle = writer.counts();
    let held = Arc::new(Mutex::new(state()));
    handle.served(run(), day(), 7).unwrap();
    let (entered, entered_seal) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel();
    let barriers = Arc::new(Mutex::new(Some((entered, released))));
    let drain = handle.run(async {}, {
        let (held, barriers) = (held.clone(), barriers.clone());
        move |handle| {
            let (held, barriers) = (held.clone(), barriers.clone());
            async move {
                let (entered, released) = barriers.lock().unwrap().take().unwrap();
                let plan = handle.prepare(&held.lock().unwrap(), read)?;
                entered.send(()).unwrap();
                released.await.unwrap();
                apply(&mut held.lock().unwrap(), &plan.events)?;
                plan.committed();
                Ok(())
            }
        }
    });
    tokio::pin!(drain);
    assert!(futures_util::poll!(&mut drain).is_pending());
    entered_seal.await.unwrap();

    let late = AssertUnwindSafe(writer.run({
        let handle = handle.clone();
        async move { handle.served(run(), day(), 3).unwrap() }
    }))
    .catch_unwind();
    tokio::pin!(late);
    let first = futures_util::poll!(&mut late);
    release.send(()).unwrap();
    drain.await.unwrap();
    let late = match first {
        std::task::Poll::Ready(result) => result,
        std::task::Poll::Pending => late.await,
    };
    let observed = handle.clone();
    let (pending, total) = writer
        .finish(async move {
            (
                observed.has_pending(),
                sessions::session(&held.lock().unwrap(), &run())
                    .unwrap()
                    .served_chars,
            )
        })
        .await;
    assert!(!pending, "finish must not leave accepted counts unsealed");
    assert_eq!(total, if late.is_ok() { 10 } else { 7 });
    assert!(late.is_err(), "final drain must close writer admission");
}

#[tokio::test(start_paused = true)]
async fn session_counts_failed_final_seal_is_reported_and_can_be_retried() {
    let writer = Writer::default();
    let handle = writer.counts();
    handle.served(run(), day(), 7).unwrap();
    let failed = handle
        .run(async {}, |_| async {
            Err(SessionError::Refused("seal failed".into()))
        })
        .await;
    assert!(matches!(failed, Err(SessionError::Refused(_))));
    assert!(handle.has_pending());
    handle
        .run(async {}, |handle| async move {
            let plan = handle.prepare(&state(), read)?;
            plan.committed();
            Ok(())
        })
        .await
        .unwrap();
    assert!(!handle.has_pending());
}
