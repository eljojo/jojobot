use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{
    Append, BatchId, LogError, LogStore, Position, SealedBatch, ValidatedSnapshot,
};
use jojobot_domain::teaching::events::{RunId, TeachingEvent};
use jojobot_domain::teaching::{DOMAIN_WIDTH, TeachingError};

use super::*;
use crate::ledger_log::REPRESENTATION_VERSION;

pub(super) fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_700_000_000 + second).expect("a moment")
}

pub(super) fn sid(name: &str) -> Sid {
    Sid(name.to_string())
}

fn mark(name: &str, domain: &str, second: i64) -> Mark {
    Mark {
        sid: sid(name),
        domain: domain.to_string(),
        taught_at: at(second),
    }
}

pub(super) async fn head(log: &dyn LogStore) -> u64 {
    log.read_from(Position::default(), 1000)
        .await
        .unwrap()
        .last()
        .map_or(0, |batch| batch.range().last.0)
}

/// **The stored spelling is pinned.** The kind and version are written into the
/// log and nothing outside this process declares them, so a rename here leaves
/// every stored record unreadable.
#[test]
fn the_stored_spelling_is_pinned() {
    let cleared = String::from_utf8(codec::encode(&TeachingEvent::Cleared {
        run: RunId("homer".into()),
    }))
    .unwrap();
    assert!(
        cleared.contains("\"event_kind\":\"TeachingCleared\""),
        "{cleared}"
    );
    assert!(cleared.contains("\"meaning_version\":1"), "{cleared}");
    let recorded = String::from_utf8(codec::encode(&TeachingEvent::Recorded {
        run: RunId("homer".into()),
        domain: "claims".into(),
        taught_at: at(0),
    }))
    .unwrap();
    assert!(
        recorded.contains("\"event_kind\":\"TeachingRecorded\""),
        "{recorded}"
    );
}

/// **An event survives its stored encoding**, and an unknown kind or version is
/// refused rather than skipped.
#[test]
fn an_event_survives_its_encoding_and_an_unknown_one_is_refused() {
    for event in [
        TeachingEvent::Recorded {
            run: RunId("homer".into()),
            domain: "claims".into(),
            taught_at: at(5),
        },
        TeachingEvent::Cleared {
            run: RunId("homer".into()),
        },
    ] {
        assert_eq!(codec::decode(&codec::encode(&event)).unwrap(), event);
    }
    let mut value: serde_json::Value =
        serde_json::from_slice(&codec::encode(&TeachingEvent::Cleared {
            run: RunId("homer".into()),
        }))
        .unwrap();
    value["meaning_version"] = 2.into();
    assert!(codec::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    value["meaning_version"] = 1.into();
    value["event_kind"] = "TeachingForgotten".into();
    assert!(codec::decode(&serde_json::to_vec(&value).unwrap()).is_err());
}

/// **The import keeps each mark's own source time and its run name, with no
/// session card anywhere**, and a second open on the same log imports nothing.
#[tokio::test]
async fn the_import_keeps_source_times_and_runs_once() {
    let log = InMemoryLog::default();
    let marks = [mark("marge", "mail", 9), mark("homer", "claims", 3)];
    let teachings = LoggedTeachings::open(Arc::new(log.clone()), &marks)
        .await
        .unwrap();
    assert_eq!(
        teachings.taught().await.unwrap().unwrap(),
        vec![
            (sid("homer"), "claims".to_string()),
            (sid("marge"), "mail".to_string())
        ]
    );
    let mut times: Vec<_> = teachings
        .seam
        .read_teaching(|state| state.history().to_vec())
        .unwrap();
    times.sort();
    assert_eq!(
        times,
        vec![
            (RunId("homer".into()), "claims".to_string(), at(3)),
            (RunId("marge".into()), "mail".to_string(), at(9)),
        ]
    );
    let imported = head(&log).await;
    assert_eq!(imported, 2);
    let again = LoggedTeachings::open(Arc::new(log.clone()), &marks)
        .await
        .unwrap();
    assert_eq!(head(&log).await, imported);
    assert_eq!(
        again.taught().await.unwrap(),
        teachings.taught().await.unwrap()
    );
}

/// **A duplicate contact and an empty clear append nothing**; a clear then a
/// contact records once more; another run's marks are untouched.
#[tokio::test]
async fn contacts_and_clears_append_only_what_changes() {
    contacts_and_clears_on(Arc::new(InMemoryLog::default())).await;
}

#[tokio::test]
async fn a6b_kept_teaching_domains_commit_as_one_batch() {
    let log = Arc::new(InMemoryLog::default());
    let teachings = crate::counted_rails::CountedTeachings::new(Arc::new(
        LoggedTeachings::open(log.clone(), &[]).await.unwrap(),
    ));
    let who = sid("homer");
    teachings
        .first_contact(&who, "claims", at(0))
        .await
        .unwrap();
    let before = Position(head(&*log).await);
    teachings.calls.reset();
    let first = teachings
        .first_contacts(
            &who,
            &[
                "claims".into(),
                "alpha".into(),
                "beta".into(),
                "alpha".into(),
            ],
            at(1),
        )
        .await
        .unwrap();
    assert_eq!(first, BTreeSet::from(["alpha".into(), "beta".into()]));
    let batches = log.read_from(before, 10).await.unwrap();
    assert_eq!(batches.len(), 1, "one answer spends in one commit");
    assert_eq!(teachings.calls.writes(), 1, "{:?}", teachings.calls.seen());
    assert_eq!(teachings.calls.seen().get("first_contacts"), Some(&1));
    assert!(teachings.has_contact(&who, "alpha").await.unwrap());
    assert!(teachings.has_contact(&who, "beta").await.unwrap());
    let before = Position(head(&*log).await);
    assert!(
        teachings
            .first_contacts(&who, &["alpha".into(), "beta".into()], at(2))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(log.read_from(before, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a6b_a_refused_teaching_batch_spends_no_domain() {
    let log = Arc::new(InMemoryLog::default());
    let teachings = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    let who = sid("homer");
    assert!(matches!(
        teachings
            .first_contacts(&who, &["alpha".into(), "é".repeat(65)], at(0))
            .await,
        Err(TeachingError::Refused(_))
    ));
    assert!(!teachings.has_contact(&who, "alpha").await.unwrap());
    assert_eq!(head(&*log).await, 0);
}

#[tokio::test]
async fn a6b_teaching_selection_runs_on_the_current_candidates() {
    let log = Arc::new(InMemoryLog::default());
    let teachings = LoggedTeachings::open(log.clone(), &[])
        .await
        .unwrap()
        .with_writer(Writer::default());
    let teachings = crate::counted_rails::CountedTeachings::new(Arc::new(teachings));
    let who = sid("homer");
    teachings.first_contact(&who, "alpha", at(0)).await.unwrap();
    let before = Position(head(&*log).await);
    teachings.calls.reset();
    let kept = teachings
        .select_contacts(
            &who,
            &["alpha".into(), "beta".into()],
            Box::new(move |untaught| {
                assert_eq!(untaught, &BTreeSet::from(["beta".into()]));
                untaught.clone()
            }),
            at(1),
        )
        .await
        .unwrap();
    assert_eq!(kept, BTreeSet::from(["beta".into()]));
    assert_eq!(teachings.calls.seen().get("select_contacts"), Some(&1));
    assert_eq!(log.read_from(before, 10).await.unwrap().len(), 1);
}

pub(super) async fn contacts_and_clears_on(log: Arc<dyn LogStore>) {
    let teachings = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    assert!(
        teachings
            .first_contact(&sid("homer"), "claims", at(0))
            .await
            .unwrap()
    );
    assert!(
        teachings
            .first_contact(&sid("bart"), "claims", at(1))
            .await
            .unwrap()
    );
    assert_eq!(head(&*log).await, 2);
    assert!(
        !teachings
            .first_contact(&sid("homer"), "claims", at(2))
            .await
            .unwrap()
    );
    teachings.forget(&sid("lisa")).await.unwrap();
    assert_eq!(head(&*log).await, 2, "nothing appended");
    teachings.forget(&sid("homer")).await.unwrap();
    assert!(
        !teachings
            .has_contact(&sid("homer"), "claims")
            .await
            .unwrap()
    );
    assert!(teachings.has_contact(&sid("bart"), "claims").await.unwrap());
    assert!(
        teachings
            .first_contact(&sid("homer"), "claims", at(3))
            .await
            .unwrap()
    );
}

#[derive(Default)]
struct PausedAppend {
    log: InMemoryLog,
    pause: std::sync::atomic::AtomicBool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl LogStore for PausedAppend {
    async fn validity(&self) -> Result<jojobot_domain::log::Validity, LogError> {
        self.log.validity().await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        if self.pause.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        self.log.append(head, batch).await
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

/// **An answer that teaches nothing new is selected from memory.** It submits no writer
/// job, whether every candidate is taught or the selection drops the untaught one.
#[tokio::test]
async fn a_selection_that_keeps_nothing_enters_no_writer() {
    let log = Arc::new(InMemoryLog::default());
    let writer = Writer::default();
    let teachings = LoggedTeachings::open(log, &[mark("homer", "alpha", 0)])
        .await
        .unwrap()
        .with_writer(writer.clone());
    let candidates = ["alpha".to_string(), "beta".to_string()];
    for (offered, untaught) in [(&candidates[..1], vec![]), (&candidates[..], vec!["beta"])] {
        let jobs = writer.submitted_jobs();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ran = seen.clone();
        let select = Box::new(move |found: &BTreeSet<String>| {
            ran.lock().unwrap().push(found.clone());
            BTreeSet::new()
        });
        let kept = teachings
            .select_contacts(&sid("homer"), offered, select, at(1))
            .await
            .unwrap();
        assert!(kept.is_empty());
        let untaught: BTreeSet<String> = untaught.into_iter().map(String::from).collect();
        assert_eq!(
            *seen.lock().unwrap(),
            [untaught],
            "the answer is composed once"
        );
        assert_eq!(writer.submitted_jobs(), jobs, "no writer job");
    }
}

/// **Two answers that compete for one domain teach it once.** The first call waits in the
/// writer on the log's append while the second selects the same domain from memory and
/// queues. The second then selects again, over the State the first call left.
#[tokio::test]
async fn competing_selections_teach_a_domain_once() {
    let log = Arc::new(PausedAppend::default());
    let writer = Writer::default();
    let teachings = LoggedTeachings::open(log.clone(), &[])
        .await
        .unwrap()
        .with_writer(writer.clone());
    let jobs = writer.submitted_jobs();
    let call = |second| {
        let teachings = teachings.clone();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let ran = seen.clone();
        let task = tokio::spawn(async move {
            let select = Box::new(move |found: &BTreeSet<String>| {
                ran.lock().unwrap().push(found.clone());
                found.clone()
            });
            teachings
                .select_contacts(&sid("homer"), &["alpha".into()], select, at(second))
                .await
                .unwrap()
        });
        (task, seen)
    };
    log.pause.store(true, std::sync::atomic::Ordering::SeqCst);
    let (first, first_seen) = call(1);
    log.entered.notified().await;
    let (second, second_seen) = call(2);
    while writer.submitted_jobs() < jobs + 2 {
        tokio::task::yield_now().await;
    }
    log.release.notify_one();
    let alpha = BTreeSet::from(["alpha".to_string()]);
    assert_eq!(first.await.unwrap(), alpha);
    assert_eq!(second.await.unwrap(), BTreeSet::new());
    assert_eq!(
        *second_seen.lock().unwrap(),
        [alpha.clone(), BTreeSet::new()]
    );
    assert_eq!(*first_seen.lock().unwrap(), [alpha]);
    assert_eq!(
        log.read_from(Position::default(), 10).await.unwrap().len(),
        1
    );
}

/// **Reads stay ready while a contact waits for the log.** The writer has entered
/// the append, so a lock held over it would stop them. Once committed, the same
/// reads must see the new mark.
#[tokio::test]
async fn teaching_reads_do_not_wait_for_another_runs_append() {
    use futures_util::FutureExt;

    let log = Arc::new(PausedAppend::default());
    let teachings = LoggedTeachings::open(log.clone(), &[mark("lisa", "claims", 0)])
        .await
        .unwrap();
    log.pause.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut contact = tokio::spawn({
        let teachings = teachings.clone();
        async move { teachings.first_contact(&sid("bart"), "mail", at(1)).await }
    });
    tokio::select! {
        () = log.entered.notified() => {}
        result = &mut contact => panic!("the contact must enter the paused append: {result:?}"),
    }
    let held = teachings.has_contact(&sid("lisa"), "claims").now_or_never();
    let absent = teachings
        .has_contact(&sid("homer"), "claims")
        .now_or_never();
    let taught = teachings.taught().now_or_never();
    log.release.notify_one();
    assert!(contact.await.unwrap().unwrap());
    assert!(matches!(held, Some(Ok(true))), "held: {held:?}");
    assert!(matches!(absent, Some(Ok(false))), "absent: {absent:?}");
    assert_eq!(
        taught.map(Result::unwrap),
        Some(Some(vec![(sid("lisa"), "claims".to_string())]))
    );
    assert!(teachings.has_contact(&sid("bart"), "mail").await.unwrap());
    assert_eq!(teachings.taught().await.unwrap().unwrap().len(), 2);
}

/// **A contact and the write after it read nothing of the log.** Teaching commits through
/// the one State every family is decided over, so it neither reads the tail before its own
/// write nor moves the head behind the next one.
#[tokio::test]
async fn a_contact_and_the_write_after_it_read_nothing_of_the_log() {
    use jojobot_domain::memory::{EntityId, NewEntity};
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let writer = world.writer();
    let seam = writer.seam().expect("the ledgers are open");
    let teachings = LoggedTeachings::over(writer, seam, &[]).await.unwrap();
    let before = world.log().reads();
    assert!(
        teachings
            .first_contact(&sid("homer"), "claims", at(0))
            .await
            .unwrap()
    );
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("person:homer".into()),
            "Homer",
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(world.log().reads(), before);
}

/// **A domain of 64 characters is admitted and one of 65 is refused with
/// nothing appended.**
#[tokio::test]
async fn the_domain_width_is_enforced_before_any_append() {
    domain_width_on(Arc::new(InMemoryLog::default())).await;
}

pub(super) async fn domain_width_on(log: Arc<dyn LogStore>) {
    let teachings = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    let fits = "d".repeat(DOMAIN_WIDTH);
    assert!(
        teachings
            .first_contact(&sid("homer"), &fits, at(0))
            .await
            .unwrap()
    );
    let wide = "d".repeat(DOMAIN_WIDTH + 1);
    assert!(matches!(
        teachings.first_contact(&sid("homer"), &wide, at(1)).await,
        Err(TeachingError::Refused(_))
    ));
    assert_eq!(head(&*log).await, 1);
}

/// **A restart replays the log to the same ledger.**
#[tokio::test]
async fn a_restart_replays_to_the_same_ledger() {
    restart_replay_on(Arc::new(InMemoryLog::default())).await;
}

pub(super) async fn restart_replay_on(log: Arc<dyn LogStore>) {
    let first = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    first
        .first_contact(&sid("homer"), "claims", at(0))
        .await
        .unwrap();
    first
        .first_contact(&sid("marge"), "mail", at(1))
        .await
        .unwrap();
    first.forget(&sid("marge")).await.unwrap();
    let second = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    assert_eq!(
        second.taught().await.unwrap(),
        first.taught().await.unwrap()
    );
    assert!(second.has_contact(&sid("homer"), "claims").await.unwrap());
}

/// **A commit whose outcome is unknown is not answered, and the next write is
/// refused until the log resolves it.** The contact is not reported as made.
#[tokio::test]
async fn an_unresolved_append_is_not_answered_and_blocks_the_next_write() {
    let log = InMemoryLog::default();
    let teachings = LoggedTeachings::open(Arc::new(log.clone()), &[])
        .await
        .unwrap();
    log.inject(Fault::DelayedCommit).await;
    assert!(matches!(
        teachings
            .first_contact(&sid("homer"), "claims", at(0))
            .await,
        Err(TeachingError::Indeterminate)
    ));
    assert!(
        teachings
            .first_contact(&sid("bart"), "claims", at(1))
            .await
            .is_err()
    );
    log.finish_delayed(true).await;
    assert!(
        !teachings
            .first_contact(&sid("homer"), "claims", at(2))
            .await
            .unwrap(),
        "the commit that landed is read back from the log, so the mark is already held"
    );
}

/// **After an append whose outcome is unknown, every read refuses** until a tail read
/// the log itself resolves; the next write that resolves it lifts the refusal.
#[tokio::test]
async fn an_unresolved_append_makes_every_read_refuse_until_it_settles() {
    let log = InMemoryLog::default();
    let teachings = LoggedTeachings::open(Arc::new(log.clone()), &[])
        .await
        .unwrap();
    teachings
        .first_contact(&sid("lisa"), "claims", at(0))
        .await
        .unwrap();
    log.inject(Fault::DelayedCommit).await;
    assert!(matches!(
        teachings
            .first_contact(&sid("homer"), "claims", at(1))
            .await,
        Err(TeachingError::Indeterminate)
    ));
    assert!(matches!(
        teachings.has_contact(&sid("homer"), "claims").await,
        Err(TeachingError::Indeterminate)
    ));
    assert!(matches!(
        teachings.taught().await,
        Err(TeachingError::Indeterminate)
    ));
    assert!(matches!(
        teachings.has_contact(&sid("lisa"), "claims").await,
        Err(TeachingError::Indeterminate)
    ));
    log.finish_delayed(true).await;
    teachings
        .first_contact(&sid("bart"), "claims", at(2))
        .await
        .unwrap();
    assert!(
        teachings
            .has_contact(&sid("homer"), "claims")
            .await
            .unwrap()
    );
    assert_eq!(teachings.taught().await.unwrap().unwrap().len(), 3);
}

/// **A head another ledger moved is a conflict, and a batch that was not committed is a store
/// failure.** Neither teaches the contact, and the same call sent again teaches it.
#[tokio::test]
async fn a_moved_head_is_a_conflict_and_an_append_that_failed_is_a_store_error() {
    let log = InMemoryLog::default();
    let first = LoggedTeachings::open(Arc::new(log.clone()), &[])
        .await
        .unwrap();
    let second = LoggedTeachings::open(Arc::new(log.clone()), &[])
        .await
        .unwrap();
    let (homer, marge) = (sid("homer"), sid("marge"));
    assert!(first.first_contact(&homer, "claims", at(0)).await.unwrap());

    let moved = second.first_contact(&marge, "claims", at(1)).await;
    assert!(matches!(moved, Err(TeachingError::Conflict)), "{moved:?}");
    assert!(
        second.has_contact(&homer, "claims").await.unwrap(),
        "the batch that moved the head is in the State"
    );
    assert!(!second.has_contact(&marge, "claims").await.unwrap());

    log.inject(Fault::BetweenMembers).await;
    let failed = second.first_contact(&marge, "claims", at(2)).await;
    assert!(matches!(failed, Err(TeachingError::Store(_))), "{failed:?}");
    assert!(!second.has_contact(&marge, "claims").await.unwrap());

    assert!(second.first_contact(&marge, "claims", at(3)).await.unwrap());
    assert_eq!(head(&log).await, 2, "one batch for each contact taught");
}

/// **A clear is dated by the newest mark the log holds**, so one that follows a contact whose
/// outcome was unknown is dated after the State has read that contact.
#[tokio::test]
async fn a_clear_after_an_unknown_outcome_is_dated_by_the_mark_that_landed() {
    let log = InMemoryLog::default();
    let teachings = LoggedTeachings::open(Arc::new(log.clone()), &[])
        .await
        .unwrap();
    let homer = sid("homer");
    log.inject(Fault::LandedWithNoFence).await;
    let lost = teachings.first_contact(&homer, "claims", at(5)).await;
    assert!(
        matches!(lost, Err(TeachingError::Indeterminate)),
        "{lost:?}"
    );
    teachings.forget(&homer).await.unwrap();
    let batches = log.read_from(Position::default(), 10).await.unwrap();
    assert_eq!(batches.len(), 2, "the contact and its clear");
    assert_eq!(batches[1].header().append_time_utc, at(5));
}

/// A batch holding one member whose envelope names `kind`, appended at the
/// log's head, as another family's writer would append it.
pub(super) async fn append_member_of_kind(log: &dyn LogStore, kind: &str) {
    append_members(log, vec![teaching_member_of_kind(kind)]).await;
}

/// A member of teaching's own family that names `kind`, built from teaching's
/// own envelope: it carries a run, as every teaching member does.
fn teaching_member_of_kind(kind: &str) -> Vec<u8> {
    let mut value: serde_json::Value =
        serde_json::from_slice(&codec::encode(&TeachingEvent::Cleared {
            run: RunId("homer".into()),
        }))
        .unwrap();
    value["event_kind"] = kind.into();
    serde_json::to_vec(&value).unwrap()
}

/// A member another family emits: the envelope of the first event the claims
/// import makes for one entity row, so it carries no run and the family's own
/// kind. The claims payload has no encoder yet, so the payload is a stand-in
/// object; teaching can pass the member only by reading the family before the
/// rest.
fn foreign_member() -> Vec<u8> {
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::claims::import::{EntityRow, Rows, import};
    let rows = Rows {
        entities: vec![EntityRow {
            key: ObjectId("alpha".into()),
            handle: "person:alpha".into(),
            kind: "person".into(),
            name: "Alpha".into(),
            source: "fixture".into(),
            boot: None,
            parent: None,
            aliases: Vec::new(),
            crm: None,
            prose: String::new(),
            badge: None,
            archived: None,
            merged_into: None,
            taken_in: None,
        }],
        ..Rows::default()
    };
    let made = import(&rows).expect("one entity row imports").remove(0);
    let envelope = jojobot_domain::log::Event {
        event_kind: made.event_kind,
        meaning_version: made.meaning_version,
        actor: made.actor,
        run: made.run,
        session_card: made.session_card,
        request: made.request,
        part: made.part,
        occurred_at: made.occurred_at,
        written_at: made.written_at,
        imported_source_time: made.imported_source_time,
        payload: serde_json::json!({ "ObjectCreated": {} }),
    };
    serde_json::to_vec(&envelope).unwrap()
}

/// One batch of these members, appended at the log's head.
pub(super) async fn append_members(log: &dyn LogStore, members: Vec<Vec<u8>>) {
    let previous = Position(head(log).await);
    let batch = SealedBatch::seal(
        BatchId(format!("mixed:{}", previous.0)),
        previous,
        at(9),
        REPRESENTATION_VERSION,
        members,
    )
    .unwrap();
    assert!(matches!(
        log.append(previous, &batch).await.unwrap(),
        Append::Committed(_)
    ));
}

/// **A teaching member that shares a batch with another family's member is
/// applied, in either order, and the position moves past the whole batch.** A
/// replay that stopped at the foreign member would drop the teaching member that
/// follows it.
pub(super) async fn a_mixed_batch_is_applied(log: Arc<dyn LogStore>, foreign_first: bool) {
    let recorded = codec::encode(&TeachingEvent::Recorded {
        run: RunId("marge".into()),
        domain: "mail".into(),
        taught_at: at(3),
    });
    let foreign = foreign_member();
    let members = if foreign_first {
        vec![foreign, recorded]
    } else {
        vec![recorded, foreign]
    };
    append_members(&*log, members).await;
    let opened = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    assert!(
        opened.has_contact(&sid("marge"), "mail").await.unwrap(),
        "the teaching member of the mixed batch is applied: {:?}",
        opened.taught().await
    );
    assert!(
        opened
            .first_contact(&sid("homer"), "claims", at(4))
            .await
            .unwrap(),
        "a write after the batch lands"
    );
    // The batch holds two events and the later write one.
    assert_eq!(
        head(&*log).await,
        3,
        "it appends at the head past the batch"
    );
}

#[tokio::test]
async fn a_teaching_member_after_a_foreign_one_in_one_batch_is_applied() {
    a_mixed_batch_is_applied(Arc::new(InMemoryLog::default()), true).await;
}

#[tokio::test]
async fn a_teaching_member_before_a_foreign_one_in_one_batch_is_applied() {
    a_mixed_batch_is_applied(Arc::new(InMemoryLog::default()), false).await;
}

/// **A member of another family is not an error for teaching.** The log holds
/// every family's batches in one order; teaching replays its own and passes the
/// rest, the position still moving past them, so a write after one lands.
#[tokio::test]
async fn a_member_of_another_family_leaves_the_replay_equal() {
    another_family_leaves_the_replay_equal(Arc::new(InMemoryLog::default())).await;
}

pub(super) async fn another_family_leaves_the_replay_equal(log: Arc<dyn LogStore>) {
    let first = LoggedTeachings::open(log.clone(), &[]).await.unwrap();
    first
        .first_contact(&sid("homer"), "claims", at(0))
        .await
        .unwrap();
    append_members(&*log, vec![foreign_member()]).await;
    let second = LoggedTeachings::open(log.clone(), &[])
        .await
        .expect("a foreign member does not stop the replay");
    assert_eq!(
        second.taught().await.unwrap(),
        first.taught().await.unwrap()
    );
    assert!(
        second
            .first_contact(&sid("marge"), "mail", at(2))
            .await
            .unwrap(),
        "a write after a foreign batch appends at the head past it"
    );
    assert_eq!(head(&*log).await, 3);
}

/// **An unknown kind of teaching's own family still fails the replay**, and
/// names the kind: meaning is fixed per kind, so a member that is teaching's
/// and not understood is never passed.
#[tokio::test]
async fn an_unknown_kind_of_teachings_own_family_fails_the_replay() {
    an_unknown_own_kind_fails_the_replay(Arc::new(InMemoryLog::default())).await;
}

pub(super) async fn an_unknown_own_kind_fails_the_replay(log: Arc<dyn LogStore>) {
    append_member_of_kind(&*log, "TeachingForgotten").await;
    let opened = LoggedTeachings::open(log, &[]).await;
    let Err(TeachingError::Store(why)) = opened else {
        panic!("the replay must fail on an unknown teaching kind");
    };
    assert!(why.contains("TeachingForgotten"), "{why}");
}

/// The default boot serves teaching from the log and leaves the legacy rows unchanged.
#[tokio::test]
async fn a_default_boot_leaves_legacy_teaching_rows_unchanged() {
    use jojobot_domain::teaching::Teachings;

    let pool = crate::testing::shared_database("default-boot-rows")
        .await
        .expect("a database of its own");
    crate::testing::booted(&pool).await;
    let folded = crate::testing::TestStore::open(&pool).await.into_folded();
    let ledger = serving(&pool, folded.writer())
        .await
        .expect("the ledger opens");
    assert!(
        ledger
            .first_contact(&sid("homer"), "claims", at(1))
            .await
            .unwrap()
    );
    assert!(
        !ledger
            .first_contact(&sid("homer"), "claims", at(2))
            .await
            .unwrap()
    );
    assert!(
        ledger
            .first_contact(&sid("marge"), "mail", at(3))
            .await
            .unwrap()
    );
    ledger.forget(&sid("marge")).await.unwrap();

    let rows: Vec<(String, String)> = import_marks(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|mark| (mark.sid.0, mark.domain))
        .collect();
    assert!(rows.is_empty(), "the log wrote legacy rows: {rows:?}");
    assert!(ledger.has_contact(&sid("homer"), "claims").await.unwrap());
    assert!(!ledger.has_contact(&sid("marge"), "mail").await.unwrap());
}

/// **The whole stored bytes of both events are pinned, byte for byte**, so a refactor of the
/// code that writes them cannot move what a later build reads. Reading a literal and writing
/// it again gives the same bytes.
#[test]
fn the_stored_bytes_of_both_events_are_pinned_byte_for_byte() {
    let events = [
        TeachingEvent::Cleared {
            run: RunId("homer".into()),
        },
        TeachingEvent::Recorded {
            run: RunId("homer".into()),
            domain: "claims".into(),
            taught_at: at(0),
        },
    ];
    let pinned = [
        r##"{"event_kind":"TeachingCleared","meaning_version":1,"actor":null,"run":"homer","session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{}}"##,
        r##"{"event_kind":"TeachingRecorded","meaning_version":1,"actor":null,"run":"homer","session_card":null,"request":null,"part":null,"occurred_at":"2023-11-14T22:13:20Z","written_at":null,"imported_source_time":null,"payload":{"domain":"claims","taught_at":"2023-11-14T22:13:20Z"}}"##,
    ];
    for (event, pinned) in events.into_iter().zip(pinned) {
        assert_eq!(String::from_utf8(codec::encode(&event)).unwrap(), pinned);
        let read = codec::decode(pinned.as_bytes()).expect("a pinned event reads");
        assert_eq!(read, event, "{pinned}");
        assert_eq!(codec::encode(&read), pinned.as_bytes());
    }
}
