use super::*;

use crate::log_snapshot::take_snapshot;

use jojobot_domain::log::projection::Member;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{Append, BatchId, SealedBatch};
use jojobot_domain::teaching::events::{RunId, TeachingEvent};

use crate::teaching_log::codec as teaching;

const SMALL: Cadence = Cadence { events: 3 };

/// `count` teaching events, each of a run of its own.
fn recorded(id: &str, count: u64) -> impl Iterator<Item = TeachingEvent> + '_ {
    (0..count).map(move |n| TeachingEvent::Recorded {
        run: RunId(format!("{id}-{n}")),
        domain: "claims".into(),
        taught_at: jiff::Timestamp::UNIX_EPOCH,
    })
}

/// Commit one batch of `count` teaching events through the State that `seam` serves.
async fn teach(seam: &Arc<crate::ledger_seam::Seam>, id: &str, count: u64) {
    let members = recorded(id, count).map(Member::Teaching).collect();
    seam.submit_members(None, members, at(0)).await.unwrap();
}

/// Append one batch of `count` teaching events to the log itself, and return the new head.
async fn append(log: &InMemoryLog, id: &str, count: u64) -> Position {
    let head = log
        .read_from(Position(0), 256)
        .await
        .unwrap()
        .last()
        .map_or(Position(0), |batch| batch.range().last);
    let members = recorded(id, count)
        .map(|event| teaching::encode(&event))
        .collect();
    let batch = SealedBatch::seal(
        BatchId(id.into()),
        head,
        jiff::Timestamp::UNIX_EPOCH,
        1,
        members,
    )
    .unwrap();
    assert_eq!(
        log.append(head, &batch).await.unwrap(),
        Append::Committed(batch.range())
    );
    batch.range().last
}

fn at(second: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(second).unwrap()
}

/// A writer that serves the State of `log`, as the serving process does.
async fn serving(log: &(impl LogStore + Clone + 'static)) -> Writer {
    let writer = Writer::default();
    writer.hold_seam(
        crate::ledger_seam::Seam::over(Arc::new(log.clone()))
            .await
            .unwrap(),
    );
    writer
}

/// A keeper opened as the serving boot opens it: from what a boot of the log restored.
async fn keeper(log: &InMemoryLog, cadence: Cadence) -> SnapshotKeeper {
    let report = crate::log_snapshot::boot(log).await.unwrap().report;
    SnapshotKeeper::open(
        Arc::new(log.clone()),
        serving(log).await,
        cadence,
        crate::log_snapshot::credited(&report),
    )
    .await
    .unwrap()
}

/// **The decision, one row per case.** Nothing past the snapshot is never due;
/// events past it are due at the event count, regardless of elapsed time.
#[tokio::test]
async fn a_snapshot_is_due_by_events_and_never_when_covered() {
    let log = InMemoryLog::default();
    let keeper = keeper(&log, SMALL).await;
    let t0 = Instant::now();
    //   (head, seconds after t0, due)
    let table = [
        (0, 0, None),
        (2, 0, None),
        (2, 59, None),
        (2, 60, None),
        (3, 61, Some(Why::Events)),
        (0, 62, None),
    ];
    for (head, after, due) in table {
        assert_eq!(
            keeper.due(Position(head), t0 + Duration::from_secs(after)),
            due,
            "head {head} at +{after}s"
        );
    }
}

/// **A snapshot taken because it is due covers the head and restarts the count.**
/// The keeper takes it through the log's own publication, so the next boot reads
/// it, and the same head is not due again.
#[tokio::test]
async fn keep_takes_a_due_snapshot_and_is_quiet_after() {
    let log = InMemoryLog::default();
    let keeper = keeper(&log, SMALL).await;
    let t0 = Instant::now();
    let head = append(&log, "alpha", 3).await;

    let taken = keeper.keep(head, t0, at(1)).await.unwrap();
    assert_eq!(taken, Some(head));
    assert_eq!(keeper.covered(), head);
    let stored = log.load_snapshot().await.unwrap().expect("published");
    assert_eq!(stored.covered_position, head);

    assert_eq!(keeper.keep(head, t0, at(2)).await.unwrap(), None);
    assert_eq!(
        log.load_snapshot().await.unwrap().unwrap().created_at,
        at(1),
        "nothing was taken again"
    );
}

/// **A flush covers whatever the newest snapshot does not, and only that.** It is
/// the after-import and the shutdown moment: any uncovered event is enough, a
/// covered head takes nothing.
#[tokio::test]
async fn flush_snapshots_an_uncovered_head_and_leaves_a_covered_one() {
    let log = InMemoryLog::default();
    let keeper = keeper(&log, SMALL).await;
    assert_eq!(keeper.flush(Position(0), at(1)).await.unwrap(), None);
    assert!(log.load_snapshot().await.unwrap().is_none());

    let head = append(&log, "alpha", 1).await;
    assert_eq!(keeper.flush(head, at(2)).await.unwrap(), Some(head));
    assert_eq!(keeper.flush(head, at(3)).await.unwrap(), None);
    assert_eq!(
        log.load_snapshot().await.unwrap().unwrap().created_at,
        at(2)
    );
}

/// **A keeper starts from the snapshot the log already holds**, so a restart does
/// not take a snapshot of a head the last process had covered.
#[tokio::test]
async fn a_new_keeper_starts_from_the_stored_snapshot() {
    let log = InMemoryLog::default();
    let head = append(&log, "alpha", 2).await;
    keeper(&log, SMALL).await.flush(head, at(1)).await.unwrap();

    let restarted = keeper(&log, SMALL).await;
    assert_eq!(restarted.covered(), head);
    assert_eq!(restarted.flush(head, at(2)).await.unwrap(), None);
}

/// **A snapshot of another build covers nothing for this build.** The log hands
/// back the newest foreign snapshot when this build has none, so the keeper must
/// not count its position: it would publish nothing and every restart would
/// replay the log. The envelope is a valid one of another projection version.
#[tokio::test]
async fn a_foreign_snapshot_does_not_suppress_this_builds_own() {
    let log = InMemoryLog::default();
    let head = append(&log, "alpha", 2).await;
    keeper(&log, SMALL).await.flush(head, at(1)).await.unwrap();
    let mut foreign = log.load_snapshot().await.unwrap().expect("published");
    foreign.projection_version = foreign.projection_version.wrapping_add(1);
    log.store_snapshot(&foreign).await.unwrap();

    let restarted = keeper(&log, SMALL).await;
    assert_eq!(restarted.covered(), head);
    assert_eq!(restarted.flush(head, at(2)).await.unwrap(), None);
    assert_eq!(
        log.load_snapshot()
            .await
            .unwrap()
            .unwrap()
            .projection_version,
        crate::log_snapshot::PROJECTION_FINGERPRINT
    );
}

/// **A refused snapshot earns no coverage, but its boot replacement does.** The
/// blob does not read, so boot replays and publishes the State it holds. The keeper
/// credits that publication and the next boot restores it.
#[tokio::test]
async fn a_snapshot_the_boot_replaces_is_coverage() {
    use sha2::{Digest, Sha256};
    let log = InMemoryLog::default();
    let head = append(&log, "alpha", 2).await;
    take_snapshot(&log, at(1)).await.unwrap();
    let mut refused = log.load_snapshot().await.unwrap().expect("published");
    refused.blob = b"not a state".to_vec();
    refused.serialized_length = refused.blob.len() as u64;
    refused.checksum = Sha256::digest(&refused.blob).into();
    log.replace_snapshot(Some(refused));
    let boot = crate::log_snapshot::boot(&log).await.unwrap();
    assert!(
        !boot.report.from_snapshot,
        "the control: the boot refuses this snapshot"
    );
    let restarted = SnapshotKeeper::open(
        Arc::new(log.clone()),
        serving(&log).await,
        SMALL,
        crate::log_snapshot::credited(&boot.report),
    )
    .await
    .unwrap();
    assert_eq!(restarted.covered(), head);
    assert_eq!(restarted.flush(head, at(2)).await.unwrap(), None);
    assert!(
        crate::log_snapshot::boot(&log)
            .await
            .unwrap()
            .report
            .from_snapshot,
        "the next boot restores from the snapshot the keeper published"
    );
}

/// **The serving loop takes a due snapshot on a tick, before it is stopped.** The
/// head holds as many events as the cadence names, so the tick takes it; a loop
/// that only flushed at its stop would never publish while the watcher waits.
#[tokio::test]
async fn the_loop_takes_a_due_snapshot_on_a_tick() {
    let log = InMemoryLog::default();
    let keeper = keeper(&log, SMALL).await;
    let head = append(&log, "alpha", 3).await;
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = keeper.run(|| Some(head), Duration::from_millis(5), async move {
        let _ = stopped.await;
    });
    let watching = async {
        while log.load_snapshot().await.unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.send(()).unwrap();
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(running, watching)
    })
    .await
    .expect("a tick published the snapshot before the stop");
    assert_eq!(keeper.covered(), head);
}

/// **Stopping the periodic loop leaves the shutdown snapshot to the writer.**
/// The cadence is far off and other shutdown tasks can still append.
#[tokio::test]
async fn the_loop_leaves_the_shutdown_snapshot_to_the_writer() {
    let log = InMemoryLog::default();
    let far = Cadence { events: 1_000_000 };
    let keeper = keeper(&log, far).await;
    let head = append(&log, "alpha", 2).await;
    keeper
        .run(|| Some(head), Duration::from_secs(3600), async {})
        .await;
    assert!(
        log.load_snapshot().await.unwrap().is_none(),
        "the periodic loop snapshotted before the writer drained"
    );
}

/// **The shutdown snapshot follows accepted writes even when their callers were
/// abandoned.** Its writer refuses later work and the next boot has no tail.
#[tokio::test]
async fn the_shutdown_snapshot_is_the_writers_last_act() {
    let log = InMemoryLog::default();
    let keeper = keeper(&log, SMALL).await;
    let writer = crate::writer::Writer::default();
    let (release, held) = tokio::sync::oneshot::channel();
    let writing = tokio::spawn({
        let (writer, log) = (writer.clone(), log.clone());
        async move {
            writer
                .run(async move {
                    held.await.unwrap();
                    append(&log, "alpha", 2).await
                })
                .await
        }
    });
    while writer.submitted_jobs() < 1 {
        tokio::task::yield_now().await;
    }
    writing.abort();
    let _ = writing.await;

    let (entered, final_started) = tokio::sync::oneshot::channel();
    let (snapshot, take) = tokio::sync::oneshot::channel();
    let finishing = tokio::spawn({
        let (writer, log) = (writer.clone(), log.clone());
        async move {
            let nested = writer.clone();
            writer
                .finish(async move {
                    entered.send(()).unwrap();
                    take.await.unwrap();
                    // Snapshot I/O uses the same writer as the accepted writes.
                    nested
                        .run(async move {
                            let head = append(&log, "beta", 1).await;
                            keeper.flush(head, at(1)).await.unwrap();
                            head
                        })
                        .await
                })
                .await
        }
    });
    while writer.submitted_jobs() < 2 {
        tokio::task::yield_now().await;
    }
    release.send(()).unwrap();
    final_started.await.unwrap();
    let late = tokio::spawn({
        let writer = writer.clone();
        async move { writer.run(async {}).await }
    });
    let rejected = tokio::time::timeout(Duration::from_secs(1), late).await;
    // Release the final job even on a broken admission gate.
    snapshot.send(()).unwrap();
    let head = finishing.await.unwrap();
    assert!(
        rejected.is_ok_and(|ended| ended.is_err()),
        "the writer admitted work after its final operation"
    );
    let stored = log.load_snapshot().await.unwrap().expect("published");
    assert_eq!(stored.covered_position, head);
    assert_eq!(head, Position(3), "the abandoned caller's write landed");
    assert!(
        log.read_from(stored.covered_position, 256)
            .await
            .unwrap()
            .is_empty()
    );
    let boot = crate::log_snapshot::boot(&log).await.unwrap();
    assert_eq!(boot.replica.applied, head);
    assert_eq!(boot.replica.projection.teaching.history().len(), 3);
}

/// **Admission closes when the final operation is queued, not when it starts.**
/// A write offered while the final operation still waits behind an accepted job
/// is refused: it could otherwise land behind the shutdown snapshot.
#[tokio::test]
async fn the_writer_refuses_work_from_the_moment_the_final_operation_is_queued() {
    let writer = crate::writer::Writer::default();
    let (release, held) = tokio::sync::oneshot::channel::<()>();
    let writing = tokio::spawn({
        let writer = writer.clone();
        async move {
            writer
                .run(async move {
                    held.await.unwrap();
                })
                .await
        }
    });
    while writer.submitted_jobs() < 1 {
        tokio::task::yield_now().await;
    }
    let finishing = tokio::spawn({
        let writer = writer.clone();
        async move { writer.finish(async {}).await }
    });
    while writer.submitted_jobs() < 2 {
        tokio::task::yield_now().await;
    }
    // The first job still holds the queue, so the final operation has not started.
    let late = tokio::spawn({
        let writer = writer.clone();
        async move { writer.run(async {}).await }
    });
    let rejected = tokio::time::timeout(Duration::from_secs(1), late).await;
    // Release the queue even on a broken admission gate.
    release.send(()).unwrap();
    writing.await.unwrap();
    finishing.await.unwrap();
    assert!(
        rejected.is_ok_and(|ended| ended.is_err()),
        "the writer admitted work while its final operation was only queued"
    );
}

#[derive(Clone, Default)]
struct Publications {
    log: InMemoryLog,
    count: Arc<std::sync::atomic::AtomicUsize>,
    /// The reads that ask the log for batches.
    reads: Arc<std::sync::atomic::AtomicUsize>,
}

impl Publications {
    fn count(&self) -> usize {
        self.count.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl LogStore for Publications {
    async fn validity(&self) -> Result<jojobot_domain::log::Validity, LogError> {
        self.log.validity().await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        self.log.append(head, batch).await
    }

    async fn read_from(&self, from: Position, bound: usize) -> Result<Vec<SealedBatch>, LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.log.read_from(from, bound).await
    }

    async fn checksum_ending_at(&self, position: Position) -> Result<Option<[u8; 32]>, LogError> {
        self.log.checksum_ending_at(position).await
    }

    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, LogError> {
        self.log.load_snapshot().await
    }

    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), LogError> {
        self.log.store_snapshot(snapshot).await?;
        self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test]
async fn publications_follow_ten_thousand_events_and_not_elapsed_time() {
    let log = Publications::default();
    let keeper = SnapshotKeeper::open(
        Arc::new(log.clone()),
        serving(&log).await,
        CADENCE,
        Position(0),
    )
    .await
    .unwrap();
    let t0 = Instant::now();
    let head = append(&log.log, "alpha", 9_999).await;
    keeper.keep(head, t0, at(1)).await.unwrap();
    keeper
        .keep(head, t0 + Duration::from_secs(3600), at(2))
        .await
        .unwrap();
    assert_eq!(log.count(), 0, "elapsed time must not publish");
    let head = append(&log.log, "beta", 1).await;
    keeper.keep(head, t0, at(3)).await.unwrap();
    assert_eq!(log.count(), 1);
    let head = append(&log.log, "gamma", 9_999).await;
    keeper.keep(head, t0, at(4)).await.unwrap();
    assert_eq!(log.count(), 1, "count restarts at the publication");
    let head = append(&log.log, "delta", 1).await;
    keeper.keep(head, t0, at(5)).await.unwrap();
    keeper
        .keep(head, t0 + Duration::from_secs(7200), at(6))
        .await
        .unwrap();
    assert_eq!(log.count(), 2);
    assert_eq!(
        log.load_snapshot().await.unwrap().unwrap().covered_position,
        head
    );
}

#[tokio::test]
async fn publications_cover_a_full_replay_and_the_writers_orderly_stop() {
    let log = Publications::default();
    let head = append(&log.log, "alpha", 2).await;
    let boot = crate::log_snapshot::boot(&log).await.unwrap();
    assert_eq!(boot.replica.applied, head);
    assert_eq!(log.count(), 1, "the full replay publishes once");
    let restored = crate::log_snapshot::boot(&log).await.unwrap();
    assert_eq!(log.count(), 1, "a restored boot does not publish");

    let keeper = SnapshotKeeper::open(
        Arc::new(log.clone()),
        serving(&log).await,
        CADENCE,
        crate::log_snapshot::credited(&restored.report),
    )
    .await
    .unwrap();
    let writer = crate::writer::Writer::default();
    let head = append(&log.log, "beta", 1).await;
    writer
        .finish(async move { keeper.flush(head, at(2)).await.unwrap() })
        .await;
    assert_eq!(log.count(), 2, "the final writer job publishes once");
    assert_eq!(
        log.load_snapshot().await.unwrap().unwrap().covered_position,
        head
    );
}

/// A committed request of the ledger family, under `id`.
fn committed(id: &str) -> jojobot_domain::request::events::LedgerEvent {
    use jojobot_domain::log::{ObjectId, RequestId};
    use jojobot_domain::request::events::{Commit, LedgerEvent, Request, RequestKey};
    LedgerEvent::RequestCommitted(Commit {
        request: Request {
            key: RequestKey {
                actor: ObjectId("alpha".into()),
                id: RequestId(id.into()),
                generation: 1,
            },
            verb: "capture".into(),
            digest: "alpha".into(),
        },
        landed: "{}".into(),
        receipt: None,
        written_at: jiff::Timestamp::UNIX_EPOCH,
        expires_at: at(10_000),
    })
}

/// **A snapshot is the State the process serves, and no batch is read to take it.** The log
/// holds a teaching batch and a request batch, both committed through the State. The next boot restores both and has no tail to replay.
#[tokio::test]
async fn a_snapshot_of_the_served_state_reads_no_batch_and_holds_every_family() {
    let log = Publications::default();
    let writer = serving(&log).await;
    let keeper = SnapshotKeeper::open(Arc::new(log.clone()), writer.clone(), SMALL, Position(0))
        .await
        .unwrap();
    let seam = writer.seam().unwrap();
    teach(&seam, "homer", 1).await;
    seam.submit(vec![committed("beta")], Vec::new(), at(1))
        .await
        .unwrap();
    let head = Position(2);

    let before = log.reads.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(keeper.flush(head, at(2)).await.unwrap(), Some(head));
    assert_eq!(
        log.reads.load(std::sync::atomic::Ordering::SeqCst),
        before,
        "a batch was read to take a snapshot of a State that holds the whole log"
    );

    let boot = crate::log_snapshot::boot(&log).await.unwrap();
    assert!(boot.report.from_snapshot);
    assert_eq!(boot.report.tail_batches, 0);
    assert!(
        boot.replica
            .projection
            .teaching
            .has_contact(&RunId("homer-0".into()), "claims"),
        "the snapshot lost the teaching family"
    );
    assert!(
        boot.replica.projection.ledger_seen,
        "the snapshot does not say the log holds a ledger event"
    );
}

/// **The State a process serves is the State a replay of its log builds**, so the snapshot a
/// boot starts from is the same whichever of the two it was taken from. The writes go through
/// the verbs of each family.
#[tokio::test]
async fn the_served_state_is_the_state_a_replay_of_the_log_builds() {
    use jojobot_domain::mailbox::MailboxName;
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let log = world.log().clone();
    let homer = EntityId("person:homer".into());
    world
        .writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let seam = world.writer().seam().unwrap();
    teach(&seam, "marge", 2).await;
    let name = MailboxName("homer".into());
    world
        .mail
        .create_mailbox(&name, &homer, None)
        .await
        .unwrap()
        .written()
        .unwrap();
    world
        .writes
        .capture(NewFact::about(
            homer.clone(),
            "a kettle".to_string(),
            jiff::civil::date(2026, 9, 1),
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    seam.submit(vec![committed("gamma")], Vec::new(), at(1))
        .await
        .unwrap();

    let (blob, covered) = seam.encoded().unwrap();
    log.replace_snapshot(None);
    let replayed = crate::log_snapshot::boot(&log).await.unwrap();
    assert!(
        !replayed.report.from_snapshot,
        "the control is a full replay"
    );
    assert_eq!(covered, replayed.replica.applied);
    let served: serde_json::Value = serde_json::from_slice(&blob).unwrap();
    let replayed = serde_json::to_value(&replayed.replica.projection).unwrap();
    let differing: Vec<_> = [
        "teaching",
        "ledger",
        "claims",
        "mail",
        "sessions",
        "ledger_seen",
    ]
    .into_iter()
    .filter(|family| served[family] != replayed[family])
    .collect();
    assert!(differing.is_empty(), "these families differ: {differing:?}");
    assert_eq!(served, replayed);
}
