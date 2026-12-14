//! **The seam over a log that is only a `LogStore`**: a write commits as one append and
//! the State a read answers from follows it. No SQL, no writer job and no rows are
//! involved: the log is the domain's in-memory one, the same that holds the shared
//! log contract, with its fault controls.

use std::sync::Arc;

use jojobot_domain::log::claims::import::{live, reconcile_kinds};
use jojobot_domain::log::claims::{
    CaptureRequest, ClaimEvent, ClaimsLender, Reads, Route, job, prepare,
};
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{BatchId, LogStore, ObjectId, Position, SealedBatch};
use jojobot_domain::memory::kinds::{self, KindSet};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, NewFact, validate_new_fact_in};

use super::fixtures::{at, event};
use crate::ledger_log::{LedgerError, REPRESENTATION_VERSION};
use crate::ledger_seam::Seam;

/// Put the completed claims import in `log`, as a booted store holds it: a write that
/// carries claims is refused until the log says so.
async fn with_import(log: &InMemoryLog) {
    with_import_declaring(log, &jojobot_domain::memory::kinds::SHIPPED).await;
}

/// [`with_import`], with the kinds the boot declares named: none leaves a State no
/// reconcile has filled.
async fn with_import_declaring(log: &InMemoryLog, shipped: &[&str]) {
    // The shipped kinds the boot declares, so a handle is judged against the State's kinds.
    let mut members: Vec<_> = jojobot_domain::log::claims::import::reconcile_kinds(
        &jojobot_domain::log::claims::State::default(),
        shipped,
        &[],
    )
    .iter()
    .map(crate::claims_log::codec::encode)
    .collect();
    members.push(crate::claims_log::codec::encode(&event(
        ClaimEvent::ImportCompleted { events: 0 },
    )));
    let import = SealedBatch::seal(
        BatchId("claims-import:0:0".into()),
        Position(0),
        at(0),
        REPRESENTATION_VERSION,
        members,
    )
    .expect("a batch");
    log.append(Position(0), &import)
        .await
        .expect("the import appends");
}

/// Where the next batch goes: past the shipped kind events and the import's end.
fn after_the_import() -> Position {
    let kinds = jojobot_domain::log::claims::import::reconcile_kinds(
        &jojobot_domain::log::claims::State::default(),
        &jojobot_domain::memory::kinds::SHIPPED,
        &[],
    );
    Position(kinds.len() as u64 + 1)
}

/// A seam over a log that already holds the completed claims import.
pub(super) async fn booted(log: &InMemoryLog) -> Arc<Seam> {
    booted_declaring(log, &jojobot_domain::memory::kinds::SHIPPED).await
}

/// [`booted`], with the kinds the boot declares named: none is a State no reconcile has
/// filled, which a kind declared afterwards fills first.
pub(super) async fn booted_declaring(log: &InMemoryLog, shipped: &[&str]) -> Arc<Seam> {
    with_import_declaring(log, shipped).await;
    Seam::over(Arc::new(log.clone()))
        .await
        .expect("the seam opens over the log")
}

pub(super) fn reads_of(seam: &Arc<Seam>) -> Reads {
    Reads::new(
        seam.clone() as Arc<dyn ClaimsLender>,
        Arc::new(|| Ok::<(), MemoryError>(())),
    )
}

/// The events that create `handle`, decided over the State the seam holds.
pub(super) fn creating(
    seam: &Seam,
    handle: &str,
    badge: &str,
) -> Vec<jojobot_domain::log::Event<ClaimEvent>> {
    creating_under(seam, handle, badge, None)
}

/// **A thing created under `parent`**: a role object is the child of the bot that
/// owns it, and only that bot or a head of the chart may merge it.
pub(super) fn creating_under(
    seam: &Seam,
    handle: &str,
    badge: &str,
    parent: Option<&str>,
) -> Vec<jojobot_domain::log::Event<ClaimEvent>> {
    let mut new = NewEntity::new(EntityId(handle.into()), handle, "fixture");
    new.parent = parent.map(|parent| EntityId(parent.into()));
    let (events, _) = seam
        .read_claims(|state| {
            jojobot_domain::log::claims::entity_write::prepare_add_entity(
                state,
                &new,
                &ObjectId(badge.into()),
            )
        })
        .unwrap_or_else(|refused| panic!("the entity is admitted: {refused:?}"));
    events
        .into_iter()
        .map(|payload| live(payload, at(1), None))
        .collect()
}

/// **A capture decided by `prepare` over the State, committed as one append, reads back
/// through `Reads`.** The thing and then the claim about it: each write is one batch of
/// the log, and the seam holds what the log holds.
#[tokio::test]
async fn a_write_decided_over_the_state_commits_as_one_append_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let homer = EntityId("person:homer".into());

    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(1))
        .await
        .expect("the thing commits");
    let fact = NewFact::about(
        homer.clone(),
        "likes donuts",
        jiff::civil::date(2026, 11, 1),
    );
    let events = seam
        .read_claims(|state| {
            let declared = state.declared_types();
            let job = job::test_job(&jojobot_domain::actor::Actor::Operator);
            let door = (job.door)(state, &declared, &fact).expect("a door");
            let mut request =
                CaptureRequest::of_fact(&fact, job::fresh_record(), Route::Verb, door);
            request.door.measures = jojobot_domain::log::claims::Measures {
                claim: (job.size)(state, job::SizeOf::New(&fact)),
                boot_floor: None,
            };
            prepare(state, &declared, &request).map_err(|refused| format!("{refused:?}"))
        })
        .unwrap_or_else(|refused| panic!("the claim is admitted: {refused:?}"));
    seam.submit(
        vec![],
        events.into_iter().map(|p| live(p, at(2), None)).collect(),
        at(2),
    )
    .await
    .expect("the claim commits");

    let held = reads.recall(&homer).await.expect("the State reads");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].content, "likes donuts");
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        3,
        "the import, the thing and the claim: one batch each"
    );
}

/// **An append whose outcome is not known is recovered before the seam answers.** The log
/// took the first write and lost its acknowledgement: the seam reads the log again in the
/// same job, so a read that follows serves the write, and the next submit appends after it.
#[tokio::test]
async fn an_indeterminate_append_is_recovered_before_the_seam_answers_and_the_next_write_follows() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    log.inject(Fault::LostAcknowledgement).await;
    let lost = seam
        .submit(vec![], creating(&seam, "person:marge", "badge-1"), at(1))
        .await;
    assert!(matches!(lost, Err(LedgerError::Indeterminate)), "{lost:?}");
    assert!(
        !seam.behind(),
        "the seam recovered the lost acknowledgement before it answered"
    );
    assert!(
        reads
            .list_entities(None)
            .await
            .expect("the State reads")
            .iter()
            .any(|entity| entity.id.as_str() == "person:marge"),
        "a read answers from the State as the log holds it: the write the log took is applied"
    );

    seam.submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await
        .expect("the next write settles from the log and commits");
    assert!(!seam.behind());
    let handles: Vec<String> = reads
        .list_entities(None)
        .await
        .expect("the State reads")
        .into_iter()
        .map(|entity| entity.id.to_string())
        .collect();
    assert!(
        handles.contains(&"person:marge".to_string())
            && handles.contains(&"person:lisa".to_string()),
        "the settled write and the new one are both held: {handles:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        3,
        "the import, the lost write and the next one, in order"
    );
}

/// **A lost acknowledgement whose catch-up fails leaves the seam behind.** A read serves
/// the State from before the write, and the next submit settles from the log first.
#[tokio::test]
async fn a_lost_acknowledgement_whose_catch_up_fails_is_settled_by_the_next_write() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let held = async || -> Vec<String> {
        let entities = reads.list_entities(None).await.expect("the State reads");
        entities.into_iter().map(|e| e.id.to_string()).collect()
    };
    let before = held().await;

    log.inject(Fault::LostAcknowledgementUnreadable).await;
    let lost = seam
        .submit(vec![], creating(&seam, "person:marge", "badge-1"), at(1))
        .await;
    assert!(matches!(lost, Err(LedgerError::Indeterminate)), "{lost:?}");
    assert!(seam.behind(), "a failed catch-up leaves the seam behind");
    assert_eq!(held().await, before, "the read is the State from before");

    seam.submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await
        .expect("the next write settles from the log and commits");
    assert!(!seam.behind());
    let after = held().await;
    assert!(
        after.contains(&"person:marge".to_string()) && after.contains(&"person:lisa".to_string()),
        "both writes are held: {after:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    let order: Vec<bool> = ["person:marge", "person:lisa"]
        .iter()
        .zip(batches.iter().skip(1))
        .map(|(handle, batch)| {
            batch.members().iter().any(|member| {
                let event = crate::claims_log::codec::decode_own(member).expect("a member");
                format!("{event:?}").contains(handle)
            })
        })
        .collect();
    assert_eq!((batches.len(), order), (3, vec![true, true]), "log order");
}

/// **The kind set a write is validated against is the State's**, with no store: empty
/// before the boot's reconcile, the shipped kinds after it.
#[tokio::test]
async fn a_write_is_validated_over_the_kind_set_the_state_holds() {
    let log = InMemoryLog::default();
    with_import_declaring(&log, &[]).await;
    let seam = Seam::over(Arc::new(log.clone()))
        .await
        .expect("the seam opens over the log");
    let fact = |subject: &str| {
        NewFact::about(
            EntityId(subject.into()),
            "a claim",
            jiff::civil::date(2026, 11, 1),
        )
    };
    let held = || KindSet::new(seam.read_claims(|state| state.declared_kinds()));

    assert!(
        validate_new_fact_in(&held(), &fact("person:homer")).is_err(),
        "a State no reconcile has filled with kinds admits none"
    );
    let reconciled = seam.read_claims(|state| reconcile_kinds(state, &kinds::SHIPPED, &[]));
    seam.submit(vec![], reconciled, at(1))
        .await
        .expect("the kinds commit");
    validate_new_fact_in(&held(), &fact("person:homer")).expect("a shipped kind is admitted");
    assert!(
        validate_new_fact_in(&held(), &fact("unicorn:sparkle")).is_err(),
        "a kind nobody declared is refused"
    );
}

/// **A head that another family moved is read up to, and the write commits after it.**
/// A teaching batch took the next position (the teaching ledger appends beside the seam
/// through the one log): the seam's first append meets a conflict, reads the tail, seals
/// again at the new head and commits, once. The State the write was decided over is the
/// State after the read, because the batch held nothing of this family's.
#[tokio::test]
async fn a_head_that_another_family_moved_is_read_up_to_and_the_write_commits() {
    use jojobot_domain::teaching::events::{RunId as TeachingRun, TeachingEvent};
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    let other = SealedBatch::seal(
        BatchId("teaching".into()),
        after_the_import(),
        at(1),
        REPRESENTATION_VERSION,
        vec![crate::teaching_log::codec::encode(
            &TeachingEvent::Cleared {
                run: TeachingRun("marge".into()),
            },
        )],
    )
    .expect("a batch");
    log.append(after_the_import(), &other)
        .await
        .expect("the other family commits");

    seam.submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await
        .expect("the write reads up to the moved head and commits");
    assert!(
        reads
            .list_entities(None)
            .await
            .expect("the State reads")
            .iter()
            .any(|entity| entity.id.as_str() == "person:lisa"),
        "the write is held"
    );
    assert_eq!(
        log.read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        3,
        "the import, the teaching batch and this write: one append each"
    );
}

/// **A head that a batch of this family moved is a conflict, not a retry.** A second
/// claims writer took the next position, so the write was decided over a State that is
/// no longer the State: the seam reads up to the head and hands the caller a conflict to
/// decide again over what it now holds. Nothing of the write is appended.
#[tokio::test]
async fn a_head_that_a_claims_batch_moved_is_a_conflict_the_caller_decides_again() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    let other = SealedBatch::seal(
        BatchId("another-claims-writer".into()),
        after_the_import(),
        at(1),
        REPRESENTATION_VERSION,
        creating(&seam, "person:bart", "badge-9")
            .iter()
            .map(crate::claims_log::codec::encode)
            .collect(),
    )
    .expect("a batch");
    log.append(after_the_import(), &other)
        .await
        .expect("the other writer commits");

    let refused = seam
        .submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await;
    assert!(matches!(refused, Err(LedgerError::Conflict)), "{refused:?}");
    let handles: Vec<String> = reads
        .list_entities(None)
        .await
        .expect("the State reads")
        .into_iter()
        .map(|entity| entity.id.to_string())
        .collect();
    assert!(
        handles.contains(&"person:bart".to_string())
            && !handles.contains(&"person:lisa".to_string()),
        "the other writer's batch is held and the refused write is not: {handles:?}"
    );
    assert_eq!(
        log.read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        2,
        "the import and the other writer's batch: the refused write appended nothing"
    );
    seam.submit(vec![], creating(&seam, "person:lisa", "badge-3"), at(3))
        .await
        .expect("decided again over the State it now holds, the write commits");
}

/// **A write the log does not commit changes nothing, and the next write is not blocked.**
/// The log took the first member of the batch and failed before the rest (the store's
/// answer is a definite non-commit): the write is refused with a store error, the State
/// does not hold it, the seam is not behind, the log holds no batch of it, and the same
/// write sent again commits.
#[tokio::test]
async fn a_write_the_log_does_not_commit_changes_nothing_and_the_next_write_commits() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    log.inject(Fault::BetweenMembers).await;
    let refused = seam
        .submit(vec![], creating(&seam, "person:marge", "badge-1"), at(1))
        .await;
    assert!(matches!(refused, Err(LedgerError::Store(_))), "{refused:?}");
    assert!(
        !seam.behind(),
        "the outcome is known: nothing was committed"
    );
    assert!(
        reads
            .list_entities(None)
            .await
            .expect("the State reads")
            .iter()
            .all(|entity| entity.id.as_str() != "person:marge"),
        "the State does not hold a write the log did not commit"
    );
    assert_eq!(
        log.read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        1,
        "the log holds the import alone"
    );

    seam.submit(vec![], creating(&seam, "person:marge", "badge-1"), at(1))
        .await
        .expect("the same write sent again commits");
    assert!(
        reads
            .list_entities(None)
            .await
            .expect("the State reads")
            .iter()
            .any(|entity| entity.id.as_str() == "person:marge"),
        "the write is held once the log commits it"
    );
}

/// **A claims member the seam cannot read still moved the head, so the write is a conflict.**
/// A second claims writer appended a member of a kind this build does not know. The seam
/// reads up to it, but its claims State did not apply the batch: sealing again would append
/// over a State that is behind the log. The caller gets the conflict, the claims are marked
/// behind and nothing of the write is appended.
#[tokio::test]
async fn a_head_moved_by_an_unreadable_claims_member_is_a_conflict() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;

    let future = br#"{"event_kind":"ClaimsSomethingNew","meaning_version":1,"actor":null,"run":null,"session_card":null,"request":null,"part":null,"occurred_at":null,"written_at":null,"imported_source_time":null,"payload":{"shape":"SomethingNew"}}"#;
    let other = SealedBatch::seal(
        BatchId("a-newer-claims-writer".into()),
        after_the_import(),
        at(1),
        REPRESENTATION_VERSION,
        vec![future.to_vec()],
    )
    .expect("a batch");
    log.append(after_the_import(), &other)
        .await
        .expect("the other writer commits");

    let refused = seam
        .submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await;
    assert!(matches!(refused, Err(LedgerError::Conflict)), "{refused:?}");
    assert!(
        seam.claims_behind(),
        "the claims State stopped at the member it could not read"
    );
    assert_eq!(
        log.read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        2,
        "the import and the unreadable batch: the refused write appended nothing"
    );
}

/// A log that lets another family append first at each of its next `moves` appends, so
/// the seam's own append meets a conflict that many times.
struct MovesTheHead {
    inner: InMemoryLog,
    moves: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl LogStore for MovesTheHead {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.inner.validity().await
    }

    async fn append(
        &self,
        expected_head: Position,
        batch: &SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        use jojobot_domain::teaching::events::{RunId as TeachingRun, TeachingEvent};
        use std::sync::atomic::Ordering;
        if self
            .moves
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
        {
            let other = SealedBatch::seal(
                BatchId(format!("teaching-{}", expected_head.0)),
                expected_head,
                at(1),
                REPRESENTATION_VERSION,
                vec![crate::teaching_log::codec::encode(
                    &TeachingEvent::Cleared {
                        run: TeachingRun("marge".into()),
                    },
                )],
            )
            .expect("a batch");
            self.inner
                .append(expected_head, &other)
                .await
                .expect("the other family commits");
        }
        self.inner.append(expected_head, batch).await
    }

    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, jojobot_domain::log::LogError> {
        self.inner.read_from(position, bound).await
    }

    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        self.inner.load_snapshot().await
    }

    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.store_snapshot(snapshot).await
    }
}

/// **A head that moves under the write twice in a row is the store's "send it again"**,
/// not a conflict the caller decides again: the State the write was decided over is
/// still the State, only the log is busy. Nothing of the write is appended.
#[tokio::test]
async fn a_head_that_moves_under_the_write_twice_is_a_store_error_to_send_again() {
    let inner = InMemoryLog::default();
    with_import(&inner).await;
    let log = Arc::new(MovesTheHead {
        inner: inner.clone(),
        moves: std::sync::atomic::AtomicUsize::new(2),
    });
    let seam = Seam::over(log).await.expect("the seam opens");

    let refused = seam
        .submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await;
    assert!(matches!(refused, Err(LedgerError::Store(_))), "{refused:?}");
    assert_eq!(
        inner
            .read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        3,
        "the import and the two teaching batches: the write appended nothing"
    );
    seam.submit(vec![], creating(&seam, "person:lisa", "badge-3"), at(3))
        .await
        .expect("sent again over a quiet log, the write commits");
}

/// **`set_prose` through `Writes` over the seam's port**, with no `Memory` behind the
/// handle. The page is decided over the State the seam holds, committed as one append,
/// and read back through `Reads`: the handle reached the log and nothing else.
#[tokio::test]
async fn set_prose_through_the_writes_handle_commits_one_append_and_reads_back() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let homer = EntityId("person:homer".into());
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(1))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );

    let stored = writes
        .set_prose(&homer, "Homer keeps bees.", None)
        .await
        .expect("the page commits");

    assert_eq!(stored, "Homer keeps bees.");
    assert!(
        reads.has_prose(&homer).await.expect("the State reads"),
        "the page the write committed is the one the State serves"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        3,
        "the import, the thing and the page: one batch each"
    );
}

/// **A page for a thing the State does not hold is refused and appends nothing.**
#[tokio::test]
async fn set_prose_through_the_writes_handle_refuses_an_unknown_thing_and_appends_nothing() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );

    let refused = writes
        .set_prose(&EntityId("person:marge".into()), "A page.", None)
        .await;

    assert!(refused.is_err(), "{refused:?}");
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 1, "only the import: nothing was appended");
}

/// A call that carries the id `id` for the bot `bot:homer`, and the scope it runs in.
pub(super) fn a_call(id: &str) -> Arc<jojobot_domain::request::Scope> {
    jojobot_domain::request::Scope::new(jojobot_domain::request::Request {
        bot: EntityId("bot:homer".into()),
        id: jojobot_domain::request::RequestId::parse(id).expect("a good id"),
        verb: "set_prose".into(),
        digest: "digest-alpha".into(),
    })
}

/// **A write that carries an id spends it in its own batch**: the page and the receipt
/// are one append, the ledger holds the id under the bot's key with what the write
/// landed, and a second write under the same id is refused as a conflict.
#[tokio::test]
async fn set_prose_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(2))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let homer = EntityId("person:homer".into());

    let scope = a_call("alpha");
    request::within(
        scope.clone(),
        request::armed(async { writes.set_prose(&homer, "Homer keeps bees.", None).await }),
    )
    .await
    .expect("the page commits");

    assert!(scope.was_spent(), "the call's id is spent");
    let held = seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    });
    assert_eq!(
        held.as_deref(),
        Some(r#"{"handle":"person:homer"}"#),
        "the ledger holds the id under the bot's key with what the write landed"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        4,
        "the import, the bot, the thing and the page with its receipt: one batch each"
    );

    let again = request::within(
        a_call("alpha"),
        request::armed(async { writes.set_prose(&homer, "A second page.", None).await }),
    )
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second write under a spent id is a conflict, not a second page: {again:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the refused write appended nothing");
}

/// **A commit whose acknowledgement was lost leaves the id unspent for this call, and
/// a resend finds it spent and answers as a repeat.** The log took the write; the seam
/// does not know; the next call settles from the log first and the ledger holds the id.
#[tokio::test]
async fn a_write_whose_acknowledgement_was_lost_answers_its_resend_as_a_repeat() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(2))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let homer = EntityId("person:homer".into());

    log.inject(Fault::LostAcknowledgement).await;
    let scope = a_call("alpha");
    let lost = request::within(
        scope.clone(),
        request::armed(async { writes.set_prose(&homer, "Homer keeps bees.", None).await }),
    )
    .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(!scope.was_spent(), "the id stays unspent for this call");
    assert!(
        !seam.behind(),
        "the seam recovered the lost acknowledgement before it answered"
    );

    // The resend: the next call settles first, and finds the id spent by the write the
    // log took.
    let resent = request::within(
        a_call("alpha"),
        request::armed(async { writes.set_prose(&homer, "Homer keeps bees.", None).await }),
    )
    .await;
    assert!(
        matches!(resent, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {resent:?}"
    );
    let held = seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    });
    assert_eq!(
        held.as_deref(),
        Some(r#"{"handle":"person:homer"}"#),
        "the ledger answers the repeat with what the first write landed"
    );
}

/// A handle over the seam's port and a booted log holding `person:homer`.
async fn writes_over_a_log_holding_homer() -> (
    jojobot_domain::log::claims::Writes,
    Reads,
    InMemoryLog,
    EntityId,
) {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let homer = EntityId("person:homer".into());
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(1))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    (writes, reads_of(&seam), log, homer)
}

/// **`capture` through `Writes` over the seam's port**, with no `Memory` behind the
/// handle and no job on the call. The claim is decided over the State, committed as
/// one append and read back through `Reads`.
#[tokio::test]
async fn capture_through_the_writes_handle_commits_one_append_and_reads_back() {
    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;

    let written = writes
        .capture(NewFact::about(
            homer.clone(),
            "likes donuts",
            jiff::civil::date(2026, 11, 1),
        ))
        .await
        .expect("the capture answers")
        .written()
        .expect("nothing blocks it");

    assert_eq!(written.content, "likes donuts");
    let held = reads.recall(&homer).await.expect("the State reads");
    assert!(
        held.iter().any(|fact| fact.id == written.id),
        "the State serves the claim the write committed: {held:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        3,
        "the import, the thing and the claim: one batch each"
    );
}

#[tokio::test]
async fn citation_writes_preserve_links_and_refuse_without_an_append() {
    use jojobot_domain::memory::{FactAddress, FactId, FactPatch};

    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let source = writes
        .capture(NewFact::about(homer.clone(), "source", day))
        .await
        .unwrap()
        .written()
        .unwrap();
    let target = writes
        .capture(NewFact::about(homer.clone(), "target", day))
        .await
        .unwrap()
        .written()
        .unwrap();
    let derived = writes
        .capture(NewFact {
            derived_from: Some(source.address()),
            ..NewFact::about(homer.clone(), "derived", day)
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    let edited = writes
        .update_fact(
            &target.address(),
            FactPatch {
                derived_from: Some(source.address()),
                ..Default::default()
            },
            &EntityId("bot:homer".into()),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let before = reads.recall(&homer).await.unwrap();
    for written in [&derived, &edited] {
        assert_eq!(written.derived_from, Some(source.address()));
        assert_eq!(
            before.iter().find(|fact| fact.id == written.id),
            Some(written)
        );
    }
    let batches = log.read_from(Position(0), 32).await.unwrap().len();
    for missing in [
        FactAddress::new(homer.clone(), FactId("f99".into())),
        FactAddress::parse("person:marge#f1").unwrap(),
    ] {
        for edit in [false, true] {
            let refused = if edit {
                writes
                    .update_fact(
                        &target.address(),
                        FactPatch {
                            derived_from: Some(missing.clone()),
                            ..Default::default()
                        },
                        &EntityId("bot:homer".into()),
                    )
                    .await
            } else {
                writes
                    .capture(NewFact {
                        derived_from: Some(missing.clone()),
                        ..NewFact::about(homer.clone(), "refused", day)
                    })
                    .await
            };
            assert!(
                refused.is_err(),
                "edit={edit}, source={missing}: {refused:?}"
            );
            assert_eq!(log.read_from(Position(0), 32).await.unwrap().len(), batches);
            assert_eq!(reads.recall(&homer).await.unwrap(), before);
        }
    }
}

#[tokio::test]
async fn happened_span_captures_preserve_optional_dates_and_refuse_an_orphan_end() {
    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let recorded = jiff::civil::date(2026, 11, 5);
    let start = Some(jiff::civil::date(2026, 11, 1));
    let end = Some(jiff::civil::date(2026, 11, 2));
    for (happened_at, happened_through) in [(None, None), (start, None), (start, end)] {
        let written = writes
            .capture(NewFact {
                happened_at,
                happened_through,
                ..NewFact::about(homer.clone(), "held", recorded)
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        assert_eq!(written.recorded_at, recorded);
        assert_eq!(
            (written.happened_at, written.happened_through),
            (happened_at, happened_through)
        );
        assert_eq!(
            reads
                .recall(&homer)
                .await
                .unwrap()
                .iter()
                .find(|fact| fact.id == written.id),
            Some(&written)
        );
    }
    let before = reads.recall(&homer).await.unwrap();
    let batches = log.read_from(Position(0), 32).await.unwrap();
    let refused = writes
        .capture(NewFact {
            happened_through: end,
            ..NewFact::about(homer.clone(), "orphan end", recorded)
        })
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidFact(reason)) if reason.contains("happened_at")),
        "{refused:?}"
    );
    assert_eq!(log.read_from(Position(0), 32).await.unwrap(), batches);
    assert_eq!(reads.recall(&homer).await.unwrap(), before);
}

#[tokio::test]
async fn happened_span_edits_preserve_history_and_refuse_an_orphan_end() {
    use jojobot_domain::memory::FactPatch;

    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let recorded = jiff::civil::date(2026, 11, 5);
    let start = Some(jiff::civil::date(2026, 11, 1));
    let end = Some(jiff::civil::date(2026, 11, 2));
    let initial = writes
        .capture(NewFact::about(homer.clone(), "held", recorded))
        .await
        .unwrap()
        .written()
        .unwrap();
    let address = initial.address();
    let caller = EntityId("bot:homer".into());
    for (patch, expected_start) in [
        (
            FactPatch {
                happened_at: start,
                ..Default::default()
            },
            start,
        ),
        (
            FactPatch {
                clear_happened_at: true,
                ..Default::default()
            },
            None,
        ),
    ] {
        let written = writes
            .update_fact(&address, patch, &caller)
            .await
            .unwrap()
            .written()
            .unwrap();
        assert_eq!(written.happened_at, expected_start);
        assert_eq!(written.happened_through, None);
        assert_eq!(written.recorded_at, recorded);
        assert_eq!(reads.recall(&homer).await.unwrap(), vec![written]);
    }
    let history = reads.claim_history(&address).await.unwrap();
    assert_eq!(
        history
            .iter()
            .map(|write| write.happened_at)
            .collect::<Vec<_>>(),
        vec![None, start, None]
    );
    assert!(history.iter().all(|write| write.recorded_at == recorded));

    // The end arrives after the start is already on file; the patch omits it.
    for patch in [
        FactPatch {
            happened_at: start,
            ..Default::default()
        },
        FactPatch {
            happened_through: end,
            ..Default::default()
        },
    ] {
        writes
            .update_fact(&address, patch, &caller)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let before = reads.recall(&homer).await.unwrap();
    assert_eq!(
        (before[0].happened_at, before[0].happened_through),
        (start, end)
    );
    let history = reads.claim_history(&address).await.unwrap();
    let batches = log.read_from(Position(0), 32).await.unwrap();
    let refused = writes
        .update_fact(
            &address,
            FactPatch {
                clear_happened_at: true,
                ..Default::default()
            },
            &caller,
        )
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidFact(reason)) if reason.contains("happened_at")),
        "{refused:?}"
    );
    assert_eq!(log.read_from(Position(0), 32).await.unwrap(), batches);
    assert_eq!(reads.recall(&homer).await.unwrap(), before);
    assert_eq!(reads.claim_history(&address).await.unwrap(), history);
}

#[tokio::test]
async fn text_bytes_captures_keep_words_details_and_provenance() {
    use jojobot_domain::memory::Provenance;

    let (writes, reads, _log, homer) = writes_over_a_log_holding_homer().await;
    for provenance in [Provenance::Testimony, Provenance::Inference] {
        for (raw, content, details) in [
            (
                "reads a|b|c pipe notation",
                "reads a|b|c pipe notation",
                "noted a|b in the margin",
            ),
            (
                r"the path is c:\dir\file and a trailing \",
                r"the path is c:\dir\file and a trailing \",
                r#"quoted it as \"exactly this\""#,
            ),
            (
                "  might prefer mornings café ❓  ",
                "might prefer mornings café ❓",
                "plain details",
            ),
        ] {
            let written = writes
                .capture(NewFact {
                    provenance,
                    details: Some(details.into()),
                    ..NewFact::about(homer.clone(), raw, jiff::civil::date(2026, 11, 1))
                })
                .await
                .unwrap()
                .written()
                .unwrap();
            assert_eq!(written.content, content);
            assert_eq!(written.details.as_deref(), Some(details));
            assert_eq!(written.provenance, provenance);
            assert_eq!(
                reads
                    .recall(&homer)
                    .await
                    .unwrap()
                    .iter()
                    .find(|fact| fact.id == written.id),
                Some(&written)
            );
        }
    }
}

#[tokio::test]
async fn text_bytes_details_keep_capture_edit_history_and_refuse_multiline_content() {
    use jojobot_domain::memory::FactPatch;

    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let first =
        "Why the rule exists.\n\nWhat it forbids.\n    an indented line\n\nWhat to do instead.";
    let initial = writes
        .capture(NewFact {
            details: Some(first.into()),
            ..NewFact::about(homer.clone(), "keeps its reasoning in paragraphs", day)
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(initial.details.as_deref(), Some(first));
    assert_eq!(initial.content, "keeps its reasoning in paragraphs");
    assert_eq!(reads.recall(&homer).await.unwrap(), vec![initial.clone()]);

    let edited = writes
        .update_fact(
            &initial.address(),
            FactPatch {
                details: Some(
                    "Edited.\r\n\r\nA windows break above, and a trailing break below.\n".into(),
                ),
                ..Default::default()
            },
            &EntityId("bot:homer".into()),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let second = "Edited.\r\n\r\nA windows break above, and a trailing break below.";
    assert_eq!(edited.details.as_deref(), Some(second));
    assert_eq!(edited.content, initial.content);
    let before = reads.recall(&homer).await.unwrap();
    assert_eq!(before, vec![edited]);
    let history = reads.claim_history(&initial.address()).await.unwrap();
    assert_eq!(
        history
            .iter()
            .map(|write| write.details.as_deref())
            .collect::<Vec<_>>(),
        vec![Some(first), Some(second)]
    );

    let batches = log.read_from(Position(0), 32).await.unwrap();
    let refused = writes
        .capture(NewFact::about(
            homer.clone(),
            "a headline\nin two lines",
            day,
        ))
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidFact(_))),
        "{refused:?}"
    );
    assert_eq!(log.read_from(Position(0), 32).await.unwrap(), batches);
    assert_eq!(reads.recall(&homer).await.unwrap(), before);
    assert_eq!(
        reads.claim_history(&initial.address()).await.unwrap(),
        history
    );
}

/// **A capture of a thing the State does not hold is refused and appends nothing.**
#[tokio::test]
async fn capture_through_the_writes_handle_refuses_an_unknown_thing_and_appends_nothing() {
    let (writes, _reads, log, _homer) = writes_over_a_log_holding_homer().await;

    let refused = writes
        .capture(NewFact::about(
            EntityId("person:marge".into()),
            "likes pearls",
            jiff::civil::date(2026, 11, 1),
        ))
        .await;

    assert!(
        !matches!(refused, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "{refused:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 2, "the import and the thing: nothing more");
}

/// **A group of captures commits as one append, and a continuation finds the
/// heading staged before it in the same call.**
#[tokio::test]
async fn capture_many_through_the_writes_handle_commits_one_append_with_its_continuation() {
    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let job = job::within(
        jojobot_domain::log::claims::capture_write::jobless_job(
            &jojobot_domain::actor::Actor::Operator,
        ),
        writes.capture_many(
            vec![
                NewFact::about(homer.clone(), "a heading", day),
                NewFact::about(homer.clone(), "a continuation", day),
            ],
            [(1usize, 0usize)].into_iter().collect(),
        ),
    );

    let written = job
        .await
        .expect("the group answers")
        .written()
        .expect("nothing blocks it");

    assert_eq!(written.len(), 2);
    assert_eq!(
        written[1]
            .fields
            .get(jojobot_domain::memory::document::CONTINUES),
        Some(&written[0].id.0),
        "the second claim continues the first"
    );
    let held = reads.recall(&homer).await.expect("the State reads");
    assert!(written.iter().all(|w| held.iter().any(|f| f.id == w.id)));
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 3, "the group is one batch");
}

/// **A group with one refused claim commits none of it.**
#[tokio::test]
async fn capture_many_through_the_writes_handle_commits_nothing_when_one_is_refused() {
    let (writes, _reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let outcome = job::within(
        jojobot_domain::log::claims::capture_write::jobless_job(
            &jojobot_domain::actor::Actor::Operator,
        ),
        writes.capture_many(
            vec![
                NewFact::about(homer.clone(), "a claim", day),
                NewFact::about(EntityId("person:marge".into()), "a stranger", day),
            ],
            Default::default(),
        ),
    )
    .await;

    assert!(
        !matches!(outcome, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "{outcome:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 2, "the import and the thing: nothing more");
}

/// **`update_fact` through `Writes` over the seam's port**: the edit is decided over
/// the State, committed as one append and read back through `Reads`.
#[tokio::test]
async fn update_fact_through_the_writes_handle_commits_one_append_and_reads_back() {
    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let claim = writes
        .capture(NewFact::about(homer.clone(), "likes donuts", day))
        .await
        .expect("the capture answers")
        .written()
        .expect("nothing blocks it");

    let edited = writes
        .update_fact(
            &claim.address(),
            jojobot_domain::memory::FactPatch {
                content: Some("likes pearls".into()),
                ..Default::default()
            },
            &EntityId("bot:homer".into()),
        )
        .await
        .expect("the edit answers")
        .written()
        .expect("nothing blocks it");

    assert_eq!(edited.content, "likes pearls");
    let held = reads.recall(&homer).await.expect("the State reads");
    assert!(
        held.iter()
            .any(|fact| fact.id == claim.id && fact.content == "likes pearls"),
        "the State serves the claim as the edit left it: {held:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        4,
        "the import, the thing, the claim, the edit"
    );
}

/// **An edit of a claim the State does not hold is refused and appends nothing.**
#[tokio::test]
async fn update_fact_through_the_writes_handle_refuses_an_unknown_claim_and_appends_nothing() {
    let (writes, _reads, log, homer) = writes_over_a_log_holding_homer().await;

    let outcome = writes
        .update_fact(
            &jojobot_domain::memory::FactAddress::new(
                homer,
                jojobot_domain::memory::FactId("f99".into()),
            ),
            jojobot_domain::memory::FactPatch {
                content: Some("nothing".into()),
                ..Default::default()
            },
            &EntityId("bot:homer".into()),
        )
        .await;

    assert!(
        !matches!(outcome, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "{outcome:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 2, "the import and the thing: nothing more");
}

/// **An edit that carries an id spends it in the batch of the edit**: the ledger holds
/// the id with the address and key the claim is filed under.
#[tokio::test]
async fn update_fact_spends_the_id_of_its_call_in_the_batch_of_the_edit() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(2))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let homer = EntityId("person:homer".into());
    let claim = writes
        .capture(NewFact::about(
            homer.clone(),
            "likes donuts",
            jiff::civil::date(2026, 11, 1),
        ))
        .await
        .expect("the capture answers")
        .written()
        .expect("nothing blocks it");

    let scope = a_call("alpha");
    Box::pin(request::within(
        scope.clone(),
        request::armed(async {
            writes
                .update_fact(
                    &claim.address(),
                    jojobot_domain::memory::FactPatch {
                        content: Some("likes pearls".into()),
                        ..Default::default()
                    },
                    &EntityId("bot:homer".into()),
                )
                .await
        }),
    ))
    .await
    .expect("the edit answers");

    assert!(scope.was_spent(), "the call's id is spent");
    let held = seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    });
    assert!(
        held.as_deref()
            .is_some_and(|landed| landed.contains(&claim.address().to_string())),
        "the ledger holds the address the edit landed under: {held:?}"
    );
}

/// **A capture that carries an id spends it in the batch of the claim**: the ledger
/// holds the id under the bot's key with the address the claim landed under, and a
/// second capture under the same id is a conflict that appends nothing.
#[tokio::test]
async fn capture_spends_the_id_of_its_call_in_the_batch_of_the_claim() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(2))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let homer = EntityId("person:homer".into());
    let day = jiff::civil::date(2026, 11, 1);

    let scope = a_call("alpha");
    let written = request::within(
        scope.clone(),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes donuts", day))
                .await
        }),
    )
    .await
    .expect("the capture answers")
    .written()
    .expect("nothing blocks it");

    assert!(scope.was_spent(), "the call's id is spent");
    let held = seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    });
    assert_eq!(
        held,
        Some(format!(r#"{{"address":"{}"}}"#, written.address())),
        "the ledger holds the address the claim landed under"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the claim and its receipt are one batch");

    let again = request::within(
        a_call("alpha"),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes pearls", day))
                .await
        }),
    )
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second capture under a spent id is a conflict: {again:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the refused capture appended nothing");
}

/// The bot `bot:homer` that the call's id is filed under, the thing `person:homer`, a
/// handle over the seam's port, and the seam and log it commits to.
pub(super) async fn writes_with_a_bot_and_homer() -> (
    jojobot_domain::log::claims::Writes,
    Arc<Seam>,
    InMemoryLog,
    EntityId,
) {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(2))
        .await
        .expect("the thing commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    (writes, seam, log, EntityId("person:homer".into()))
}

/// What the ledger holds for the id `alpha` under the key of `bot:homer`.
pub(super) fn landed_under_alpha(seam: &Seam) -> Option<String> {
    seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    })
}

fn a_job() -> job::CaptureJob {
    jojobot_domain::log::claims::capture_write::jobless_job(&jojobot_domain::actor::Actor::Operator)
}

/// **A group of captures that carries an id spends it in the batch of the group**: the
/// ledger holds every address the group landed under, and a second group under the same
/// id is a conflict that appends nothing.
#[tokio::test]
async fn capture_many_spends_the_id_of_its_call_in_the_batch_of_the_group() {
    use jojobot_domain::request;

    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let group = |first: &str, second: &str| {
        vec![
            NewFact::about(homer.clone(), first, day),
            NewFact::about(homer.clone(), second, day),
        ]
    };

    let scope = a_call("alpha");
    let written = Box::pin(job::within(
        a_job(),
        request::within(
            scope.clone(),
            request::armed(async {
                writes
                    .capture_many(group("a heading", "a second claim"), Default::default())
                    .await
            }),
        ),
    ))
    .await
    .expect("the group answers")
    .written()
    .expect("nothing blocks it");

    assert!(scope.was_spent(), "the call's id is spent");
    let landed = landed_under_alpha(&seam).expect("the ledger holds the id");
    for fact in &written {
        assert!(
            landed.contains(&fact.address().to_string()),
            "the receipt names {}: {landed}",
            fact.address()
        );
    }
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the group and its receipt are one batch");

    let again = Box::pin(job::within(
        a_job(),
        request::within(
            a_call("alpha"),
            request::armed(async {
                writes
                    .capture_many(group("another", "and another"), Default::default())
                    .await
            }),
        ),
    ))
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second group under a spent id is a conflict: {again:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the refused group appended nothing");
}

/// **A capture whose acknowledgement was lost answers its resend as a repeat**: the
/// log took the write, the id is unspent for the first call and the seam is behind,
/// and the resend settles first and finds the id spent.
#[tokio::test]
async fn a_capture_whose_acknowledgement_was_lost_answers_its_resend_as_a_repeat() {
    use jojobot_domain::request;

    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let day = jiff::civil::date(2026, 11, 1);

    log.inject(Fault::LostAcknowledgement).await;
    let scope = a_call("alpha");
    let lost = request::within(
        scope.clone(),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes donuts", day))
                .await
        }),
    )
    .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(!scope.was_spent(), "the id stays unspent for this call");
    assert!(
        !seam.behind(),
        "the seam recovered the lost acknowledgement before it answered"
    );

    let resent = request::within(
        a_call("alpha"),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes donuts", day))
                .await
        }),
    )
    .await;
    assert!(
        matches!(resent, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {resent:?}"
    );
    assert!(
        landed_under_alpha(&seam).is_some_and(|landed| landed.contains("person:homer#")),
        "the ledger holds what the first write landed"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the claim was written once");
}

/// **The same for a group of captures.**
#[tokio::test]
async fn a_capture_group_whose_acknowledgement_was_lost_answers_its_resend_as_a_repeat() {
    use jojobot_domain::request;

    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let group = || {
        vec![
            NewFact::about(homer.clone(), "a heading", day),
            NewFact::about(homer.clone(), "a second claim", day),
        ]
    };

    log.inject(Fault::LostAcknowledgement).await;
    let scope = a_call("alpha");
    let lost = Box::pin(job::within(
        a_job(),
        request::within(
            scope.clone(),
            request::armed(async { writes.capture_many(group(), Default::default()).await }),
        ),
    ))
    .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(!scope.was_spent(), "the id stays unspent for this call");

    let resent = Box::pin(job::within(
        a_job(),
        request::within(
            a_call("alpha"),
            request::armed(async { writes.capture_many(group(), Default::default()).await }),
        ),
    ))
    .await;
    assert!(
        matches!(resent, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {resent:?}"
    );
    assert!(
        landed_under_alpha(&seam).is_some(),
        "the ledger holds the id"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the group was written once");
}

/// **An edit whose acknowledgement was lost answers its resend as a repeat.**
#[tokio::test]
async fn an_edit_whose_acknowledgement_was_lost_answers_its_resend_as_a_repeat() {
    use jojobot_domain::request;

    let (writes, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let claim = writes
        .capture(NewFact::about(
            homer.clone(),
            "likes donuts",
            jiff::civil::date(2026, 11, 1),
        ))
        .await
        .expect("the capture answers")
        .written()
        .expect("nothing blocks it");
    let edit = |content: &str| jojobot_domain::memory::FactPatch {
        content: Some(content.into()),
        ..Default::default()
    };
    let caller = EntityId("bot:homer".into());

    log.inject(Fault::LostAcknowledgement).await;
    let scope = a_call("alpha");
    let lost = Box::pin(request::within(
        scope.clone(),
        request::armed(async {
            writes
                .update_fact(&claim.address(), edit("likes pearls"), &caller)
                .await
        }),
    ))
    .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(!scope.was_spent(), "the id stays unspent for this call");

    let resent = Box::pin(request::within(
        a_call("alpha"),
        request::armed(async {
            writes
                .update_fact(&claim.address(), edit("likes pearls"), &caller)
                .await
        }),
    ))
    .await;
    assert!(
        matches!(resent, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {resent:?}"
    );
    assert!(
        landed_under_alpha(&seam).is_some(),
        "the ledger holds the id"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 5, "the edit was written once");
}

/// A heartbeat home kept in a list, with a clear that can be made to fail, so a case
/// reads what a write told it and in which order.
#[derive(Default)]
pub(super) struct HomeDouble {
    told: std::sync::Mutex<Vec<String>>,
    clear_fails: std::sync::atomic::AtomicBool,
    keep_fails: std::sync::atomic::AtomicBool,
    /// The row of each role: its moment and the instant it was kept, which a reboot loads.
    rows: std::sync::Mutex<std::collections::BTreeMap<String, (String, jiff::Timestamp)>>,
}

impl HomeDouble {
    fn told(&self) -> Vec<String> {
        self.told.lock().expect("the list").clone()
    }

    fn rows(&self) -> Vec<(String, String, jiff::Timestamp)> {
        self.rows
            .lock()
            .expect("the rows")
            .iter()
            .map(|(role, (moment, kept_at))| (role.clone(), moment.clone(), *kept_at))
            .collect()
    }

    fn keep_row(&self, role: &EntityId, moment: &str) -> jiff::Timestamp {
        let kept_at = jiff::Timestamp::now();
        self.rows
            .lock()
            .expect("the rows")
            .insert(role.to_string(), (moment.to_string(), kept_at));
        kept_at
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::lease_home::LeaseHome for HomeDouble {
    async fn renewal(
        &self,
        role: &EntityId,
    ) -> Result<Option<(String, jiff::Timestamp)>, MemoryError> {
        Ok(self
            .rows
            .lock()
            .expect("the rows")
            .get(role.as_str())
            .cloned())
    }

    async fn keep(&self, role: &EntityId, moment: &str) -> Result<jiff::Timestamp, MemoryError> {
        self.told
            .lock()
            .expect("the list")
            .push(format!("keep:{role}:{moment}"));
        if self.keep_fails.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(MemoryError::Store("the home cannot be written".into()));
        }
        Ok(self.keep_row(role, moment))
    }

    async fn keep_in_place(
        &self,
        role: &EntityId,
        _handle: &EntityId,
        moment: &str,
        _session: Option<&str>,
    ) -> Result<jiff::Timestamp, MemoryError> {
        self.told
            .lock()
            .expect("the list")
            .push(format!("keep_in_place:{role}:{moment}"));
        Ok(self.keep_row(role, moment))
    }

    async fn clear(&self, role: &EntityId) -> Result<(), MemoryError> {
        self.told
            .lock()
            .expect("the list")
            .push(format!("clear:{role}"));
        if self.clear_fails.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(MemoryError::Store("the home cannot be written".into()));
        }
        self.rows.lock().expect("the rows").remove(role.as_str());
        Ok(())
    }
}

/// A handle over a log holding `role:alpha` (filed under `badge-r`, a child of
/// `bot:homer`) and the heartbeat home double it tells.
pub(super) async fn writes_over_a_role() -> (
    jojobot_domain::log::claims::Writes,
    Reads,
    Arc<Seam>,
    InMemoryLog,
    Arc<HomeDouble>,
) {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "bot:homer", "badge-b"), at(1))
        .await
        .expect("the bot commits");
    let mut role = NewEntity::new(EntityId("role:alpha".into()), "Alpha", "fixture");
    role.parent = Some(EntityId("bot:homer".into()));
    let (events, _) = seam
        .read_claims(|state| {
            jojobot_domain::log::claims::entity_write::prepare_add_entity(
                state,
                &role,
                &ObjectId("badge-r".into()),
            )
        })
        .unwrap_or_else(|refused| panic!("the role is admitted: {refused:?}"));
    seam.submit(
        vec![],
        events
            .into_iter()
            .map(|payload| live(payload, at(2), None))
            .collect(),
        at(2),
    )
    .await
    .expect("the role commits");
    let home = Arc::new(HomeDouble::default());
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    )
    .with_lease_home(home.clone());
    (writes, reads_of(&seam), seam, log, home)
}

/// The claim of `role:alpha` by `claimant` at `moment`, as the engine writes it.
fn a_claim_of_the_role(claimant: &str, moment: &str) -> NewFact {
    use jojobot_domain::session::role_write::RoleWrite;

    let patch = RoleWrite::Claim {
        claimant,
        now: moment.parse().expect("a moment"),
        agent: None,
        runs_agent: None,
    }
    .patch("alpha");
    let mut claim = NewFact::about(
        EntityId("role:alpha".into()),
        jojobot_domain::session::role_keys::role_claim_content(claimant),
        jiff::civil::date(2026, 11, 25),
    );
    claim.fields = patch.fields;
    claim.derived = patch.derived;
    claim.session = patch.session;
    claim
}

/// **A claim of a role clears the heartbeat home after its batch landed**, and a
/// renewal that appends nothing keeps its moment in the home in place and in the State.
/// A new holder's claim clears the row again, so it never holds a previous holder's
/// moment.
#[tokio::test]
async fn a_role_claimed_renewed_and_claimed_again_tells_the_home_in_that_order() {
    use jojobot_domain::session::role_write::RoleWrite;

    let (writes, reads, _seam, _log, home) = writes_over_a_role().await;
    let first = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(home.told(), ["clear:badge-r"], "a claim clears the row");

    let renewed = writes
        .update_fact(
            &first.address(),
            RoleWrite::Renew {
                claimant: "alpha",
                at: "2026-11-25T01:30:00Z".parse().expect("a moment"),
            }
            .patch("alpha"),
            &EntityId("bot:homer".into()),
        )
        .await
        .expect("the renewal answers")
        .written()
        .expect("nothing blocks it");

    assert_eq!(
        renewed.fields.get(jojobot_domain::session::ROLE_CLAIMED_AT),
        Some(&"2026-11-25T01:30:00Z".to_string())
    );
    assert_eq!(
        home.told(),
        [
            "clear:badge-r",
            "keep_in_place:badge-r:2026-11-25T01:30:00Z"
        ],
        "a plain renewal is kept in the home in place and appends nothing"
    );
    let served = reads
        .fields(&EntityId("role:alpha".into()))
        .await
        .expect("the State reads");
    assert_eq!(
        served.get(jojobot_domain::session::ROLE_CLAIMED_AT),
        Some(&"2026-11-25T01:30:00Z".to_string()),
        "the State serves the renewal"
    );

    // A release by the holder, then a claim by another: the row is cleared again.
    let engine = jojobot_domain::log::claims::capture_write::jobless_job(
        &jojobot_domain::actor::Actor::System("jojobot".into()),
    );
    Box::pin(job::within(
        engine,
        writes.update_fact(
            &first.address(),
            RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
            &EntityId("bot:homer".into()),
        ),
    ))
    .await
    .expect("the release answers")
    .written()
    .expect("nothing blocks it");
    writes
        .capture(a_claim_of_the_role("beta", "2026-11-25T02:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    let told = home.told();
    assert_eq!(
        told.iter().filter(|op| op.starts_with("clear:")).count(),
        3,
        "the first claim, the release and the second claim each clear the row: {told:?}"
    );
}

/// **A home that cannot be written after the batch landed does not fail the call**: the
/// write landed and the log holds the moment.
#[tokio::test]
async fn a_home_that_cannot_be_cleared_after_the_claim_landed_does_not_fail_the_call() {
    let (writes, reads, _seam, _log, home) = writes_over_a_role().await;
    home.clear_fails
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let claim = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the call answers although the home failed")
        .written()
        .expect("nothing blocks it");

    assert_eq!(home.told(), ["clear:badge-r"], "the home was tried");
    let held = reads
        .recall(&EntityId("role:alpha".into()))
        .await
        .expect("the State reads");
    assert!(
        held.iter().any(|fact| fact.id == claim.id),
        "the log holds the claim: {held:?}"
    );
}

/// **A write whose commit is not known writes nothing to the home**: the next write
/// settles from the log first.
#[tokio::test]
async fn an_indeterminate_claim_writes_nothing_to_the_home() {
    let (writes, _reads, seam, log, home) = writes_over_a_role().await;

    log.inject(Fault::LostAcknowledgement).await;
    let lost = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await;

    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(
        !seam.behind(),
        "the seam recovered the lost acknowledgement before it answered"
    );
    assert!(
        home.told().is_empty(),
        "the home is not told of a batch that may not have landed: {:?}",
        home.told()
    );
}

/// The events that capture `content` about `subject`, decided over the State the seam holds.
fn capturing(
    seam: &Seam,
    subject: &EntityId,
    content: &str,
) -> Vec<jojobot_domain::log::Event<ClaimEvent>> {
    let fact = NewFact::about(subject.clone(), content, jiff::civil::date(2026, 11, 1));
    seam.read_claims(|state| {
        let declared = state.declared_types();
        let job = job::test_job(&jojobot_domain::actor::Actor::Operator);
        let door = (job.door)(state, &declared, &fact).expect("a door");
        let mut request = CaptureRequest::of_fact(&fact, job::fresh_record(), Route::Verb, door);
        request.door.measures = jojobot_domain::log::claims::Measures {
            claim: (job.size)(state, job::SizeOf::New(&fact)),
            boot_floor: None,
        };
        prepare(state, &declared, &request).map_err(|refused| format!("{refused:?}"))
    })
    .unwrap_or_else(|refused| panic!("the claim is admitted: {refused:?}"))
    .into_iter()
    .map(|payload| live(payload, at(2), None))
    .collect()
}

/// **`merge` through `Writes` over the seam's port**, with no `Memory` behind the
/// handle. The duplicate is folded into the survivor as one append, the receipt names
/// what the State holds after it, and `Reads` serves the duplicate's claim from the
/// survivor.
#[tokio::test]
async fn merge_through_the_writes_handle_folds_one_thing_into_another_and_reads_back() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let (homer, marge) = (
        EntityId("person:homer".into()),
        EntityId("person:marge".into()),
    );
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(1))
        .await
        .expect("the survivor commits");
    seam.submit(vec![], creating(&seam, "person:marge", "badge-2"), at(1))
        .await
        .expect("the duplicate commits");
    seam.submit(vec![], capturing(&seam, &marge, "likes jazz"), at(2))
        .await
        .expect("the claim commits");
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );

    let merged = writes
        .merge(
            &marge,
            &homer,
            Some("one person"),
            jiff::civil::date(2026, 11, 2),
            &EntityId("bot:lisa".into()),
            None,
        )
        .await
        .expect("the merge commits");

    assert_eq!(merged.folded, marge);
    assert_eq!(merged.survivor.id, homer);
    assert_eq!(merged.rehomed, 1);
    assert_eq!(merged.record.subject, homer);
    let served = reads.recall(&homer).await.expect("the State reads");
    assert!(
        served.iter().any(|fact| fact.content == "likes jazz"),
        "the duplicate's claim is served from the survivor: {served:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        5,
        "the import, two things, the claim and the merge: one batch each"
    );
}

/// **A merge that carries an id spends it in its own batch**: the fold and the receipt
/// are one append, the ledger holds the id under the bot's key with who was folded
/// into whom, and a second merge under the same id is a conflict.
#[tokio::test]
async fn merge_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    for (handle, badge) in [
        ("bot:homer", "badge-b"),
        ("person:lisa", "badge-1"),
        ("person:marge", "badge-2"),
        ("person:milhouse", "badge-3"),
    ] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let (lisa, marge, milhouse) = (
        EntityId("person:lisa".into()),
        EntityId("person:marge".into()),
        EntityId("person:milhouse".into()),
    );
    let caller = EntityId("bot:homer".into());
    let day = jiff::civil::date(2026, 11, 2);

    let scope = a_call("alpha");
    request::within(
        scope.clone(),
        request::armed(async { writes.merge(&marge, &lisa, None, day, &caller, None).await }),
    )
    .await
    .expect("the merge commits");

    assert!(scope.was_spent(), "the call's id is spent");
    let held = seam.read(|ledger| {
        ledger
            .lookup(
                &ObjectId("badge-b".into()),
                &jojobot_domain::log::RequestId("alpha".into()),
                jiff::Timestamp::now(),
            )
            .map(|commit| commit.landed.clone())
    });
    assert_eq!(
        held.as_deref(),
        Some(r#"{"folded":"person:marge","survivor":"person:lisa"}"#),
        "the ledger holds the id under the bot's key with what the write landed"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        6,
        "the import, four things and the merge with its receipt: one batch each"
    );

    let again = request::within(
        a_call("alpha"),
        request::armed(async {
            writes
                .merge(&milhouse, &lisa, None, day, &caller, None)
                .await
        }),
    )
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second merge, of another thing, under a spent id is a conflict: {again:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 6, "the refused merge appended nothing");
}

/// **`retract_with_claim` through `Writes` over the seam's port.** The claim is taken
/// back, its account is written and the companion claim follows, all in one append.
#[tokio::test]
async fn retract_with_claim_through_the_writes_handle_commits_both_in_one_append() {
    let (writes, reads, log, homer) = writes_over_a_log_holding_homer().await;
    let day = jiff::civil::date(2026, 11, 1);
    let first = writes
        .capture(NewFact::about(homer.clone(), "likes donuts", day))
        .await
        .expect("captured")
        .written()
        .expect("admitted");

    let (taken_back, companion) = writes
        .retract_with_claim(
            &first.address(),
            Some("mistaken"),
            day,
            &EntityId("bot:lisa".into()),
            None,
            NewFact::about(homer.clone(), "likes bagels", day),
        )
        .await
        .expect("retracted")
        .written()
        .expect("admitted");

    assert_eq!(taken_back.retracted.id, first.id);
    assert_eq!(companion.content, "likes bagels");
    let served = reads.recall(&homer).await.expect("the State reads");
    assert!(
        served.iter().any(|fact| fact.id == taken_back.record.id),
        "the account of the retraction is served: {served:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        4,
        "the import, the thing, the claim and the retraction with its claim: one batch each"
    );
}

/// **A port that lends no State until a verb has settled it**, as a seam does while its
/// claims State is behind the log (see `ClaimsLender::lend`): the first `settle` after
/// the State was withheld brings it back.
///
/// **An invented double, not an observed one.** It follows the documented contract of
/// `lend` and nothing the seam emitted: a seam lends its State at the last applied batch
/// while it is behind, and withholds it only while a claims member cannot be read, which no
/// case here builds.
struct WithholdsUntilSettled {
    port: crate::ledger_seam::SeamPort,
    withheld: std::sync::atomic::AtomicBool,
}

impl jojobot_domain::log::claims::ClaimsLender for WithholdsUntilSettled {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        !self.withheld.load(std::sync::atomic::Ordering::SeqCst)
            && jojobot_domain::log::claims::ClaimsLender::lend(&self.port, read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for WithholdsUntilSettled {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        !self.withheld.load(std::sync::atomic::Ordering::SeqCst)
            && jojobot_domain::log::projection::FamilyLender::lend(&self.port, read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for WithholdsUntilSettled {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.withheld
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.port.settle().await
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        self.port.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.port.app_attempt(key)
    }
}

/// **A retraction with a companion claim settles the State before it reads the kinds.**
/// While the port withholds its State until a verb settles it, the retraction checks its
/// companion claim against the kinds the State holds, so it must enter the verb, and
/// settle, before that read: otherwise a client that only retracts is refused for as long
/// as no other verb settles.
#[tokio::test]
async fn a_retraction_with_a_companion_claim_settles_the_state_before_it_reads_the_kinds() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let homer = EntityId("person:homer".into());
    seam.submit(vec![], creating(&seam, "person:homer", "badge-1"), at(1))
        .await
        .expect("the thing commits");
    let port = Arc::new(WithholdsUntilSettled {
        port: crate::ledger_seam::SeamPort(seam.clone()),
        withheld: std::sync::atomic::AtomicBool::new(false),
    });
    let writes = Writes::over_log(port.clone(), Clock::Real);
    let reads = reads_of(&seam);
    let day = jiff::civil::date(2026, 11, 1);
    let first = writes
        .capture(NewFact::about(homer.clone(), "likes donuts", day))
        .await
        .expect("captured")
        .written()
        .expect("admitted");

    port.withheld
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let retracted = writes
        .retract_with_claim(
            &first.address(),
            Some("mistaken"),
            day,
            &EntityId("bot:lisa".into()),
            None,
            NewFact::about(homer.clone(), "likes bagels", day),
        )
        .await
        .expect("the retraction settles the State first and lands")
        .written()
        .expect("admitted");

    assert_eq!(retracted.1.content, "likes bagels");
    let served = reads.recall(&homer).await.expect("the State reads");
    assert!(
        served.iter().any(|fact| fact.content == "likes bagels"),
        "the companion claim is served: {served:?}"
    );
}

/// **A retraction of a claim the State does not hold is refused and appends nothing.**
#[tokio::test]
async fn retract_through_the_writes_handle_refuses_an_unknown_claim_and_appends_nothing() {
    use jojobot_domain::memory::{FactAddress, FactId};

    let (writes, _reads, log, homer) = writes_over_a_log_holding_homer().await;

    let refused = writes
        .retract(
            &FactAddress::new(homer, FactId("f9".into())),
            None,
            jiff::civil::date(2026, 11, 1),
            &EntityId("bot:lisa".into()),
            None,
        )
        .await;

    assert!(refused.is_err(), "{refused:?}");
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 2, "the import and the thing: nothing more");
}
/// A handle over the seam's port alone: no `Memory` stands behind it, so a verb that
/// has not moved answers a store error and one that has moved reaches the log.
fn writes_over(seam: &Arc<Seam>) -> jojobot_domain::log::claims::Writes {
    jojobot_domain::log::claims::Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        jojobot_domain::clock::Clock::Real,
    )
}

async fn batches_in(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// **`add_entity` through `Writes` over the port**: the thing is decided over the State,
/// committed as one append, and read back; the handle reached the log and nothing else.
#[tokio::test]
async fn add_entity_through_the_writes_handle_commits_one_append_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let writes = writes_over(&seam);

    let made = writes
        .add_entity(NewEntity::new(
            EntityId("person:homer".into()),
            "Homer",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    let jojobot_domain::memory::Guarded::Written(entity) = made else {
        panic!("a new name is admitted: {made:?}");
    };
    assert_eq!(entity.id, EntityId("person:homer".into()));
    assert!(
        entity.badge.is_some(),
        "the thing wears the key the handle minted"
    );
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert!(
        listed.iter().any(|row| row.id == entity.id),
        "the State serves what the write committed"
    );
    assert_eq!(batches_in(&log).await, 2, "the import and the thing");
}

/// **A key already held is drawn again.** The first draw names a thing the State holds;
/// the handle takes the next, so the new thing never revises an old one.
#[tokio::test]
async fn add_entity_through_the_writes_handle_redraws_a_key_the_state_holds() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "person:homer", "taken"), at(1))
        .await
        .expect("the first thing commits");
    let draws = Arc::new(std::sync::Mutex::new(vec!["fresh", "taken"]));
    let writes = writes_over(&seam).drawing(Arc::new({
        let draws = draws.clone();
        move || {
            draws
                .lock()
                .expect("draws")
                .pop()
                .expect("a draw")
                .to_string()
        }
    }));

    let made = writes
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Marge",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    let jojobot_domain::memory::Guarded::Written(entity) = made else {
        panic!("a new name is admitted: {made:?}");
    };
    assert_eq!(entity.badge.as_deref(), Some("fresh"));
}

/// **A name the guard blocks is a block and appends nothing.**
#[tokio::test]
async fn add_entity_through_the_writes_handle_blocks_a_near_name_and_appends_nothing() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writes = writes_over(&seam);
    writes
        .add_entity(NewEntity::new(
            EntityId("person:homer-simpson".into()),
            "Homer Simpson",
            "fixture",
        ))
        .await
        .expect("the first commits");
    let before = batches_in(&log).await;

    let made = writes
        .add_entity(NewEntity::new(
            EntityId("person:homer".into()),
            "Homer",
            "fixture",
        ))
        .await
        .expect("a block is an answer");

    assert!(
        matches!(made, jojobot_domain::memory::Guarded::Blocked { .. }),
        "{made:?}"
    );
    assert_eq!(batches_in(&log).await, before, "a block appends nothing");
}

/// **`update_entity` through `Writes`**: the labels change in the State and the edit is
/// one append; a thing the State does not hold is refused and appends nothing.
#[tokio::test]
async fn update_entity_through_the_writes_handle_edits_the_labels_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let writes = writes_over(&seam);
    let homer = EntityId("person:homer".into());
    writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("the thing commits");
    let before = batches_in(&log).await;

    let patch = jojobot_domain::memory::EntityPatch {
        name: Some("Homer J".into()),
        ..Default::default()
    };
    let edited = writes
        .update_entity(&homer, patch.clone())
        .await
        .expect("the edit commits");

    let jojobot_domain::memory::Guarded::Written(entity) = edited else {
        panic!("the edit is admitted: {edited:?}");
    };
    assert_eq!(entity.name, "Homer J");
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert_eq!(
        listed
            .iter()
            .find(|row| row.id == homer)
            .map(|row| row.name.as_str()),
        Some("Homer J")
    );
    assert_eq!(batches_in(&log).await, before + 1);

    let refused = writes
        .update_entity(&EntityId("person:marge".into()), patch)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        batches_in(&log).await,
        before + 1,
        "a refusal appends nothing"
    );
}

/// **`archive_entity` through `Writes`**: the thing reads back archived with the reason,
/// as one append.
#[tokio::test]
async fn archive_entity_through_the_writes_handle_archives_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let writes = writes_over(&seam);
    let homer = EntityId("person:homer".into());
    writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("the thing commits");
    let before = batches_in(&log).await;

    let entity = writes
        .archive_entity(&homer, "a duplicate", None)
        .await
        .expect("the archive commits");

    assert_eq!(
        entity.archived.as_ref().map(|a| a.reason.as_str()),
        Some("a duplicate")
    );
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert!(
        listed
            .iter()
            .any(|row| row.id == homer && row.archived.is_some()),
        "the State serves the thing archived"
    );
    assert_eq!(batches_in(&log).await, before + 1);
}

/// **`restore_entity` with no history claim through `Writes`**: the archived thing
/// reads back live, the answer names what was cleared, and no claim is written.
#[tokio::test]
async fn restore_entity_through_the_writes_handle_restores_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let writes = writes_over(&seam);
    let homer = EntityId("person:homer".into());
    writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("the thing commits");
    writes
        .archive_entity(&homer, "a duplicate", None)
        .await
        .expect("the archive commits");
    let before = batches_in(&log).await;

    let (entity, was, fact) = writes
        .restore_entity(&homer, None, None)
        .await
        .expect("the restore commits");

    assert!(entity.archived.is_none(), "{entity:?}");
    assert_eq!(was.reason, "a duplicate");
    assert!(fact.is_none(), "no history asked, no claim written");
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert!(
        listed
            .iter()
            .any(|row| row.id == homer && row.archived.is_none()),
        "the State serves the thing live"
    );
    assert_eq!(batches_in(&log).await, before + 1);

    let again = writes.restore_entity(&homer, None, None).await;
    assert!(again.is_err(), "a live thing is not restored: {again:?}");
    assert_eq!(
        batches_in(&log).await,
        before + 1,
        "a refusal appends nothing"
    );
}

/// **`rename_entity` with no reason claim through `Writes`**: the thing answers to its
/// new handle in the State, as one append; a name the guard blocks answers the block
/// and appends nothing.
#[tokio::test]
async fn rename_entity_through_the_writes_handle_moves_the_handle_and_reads_back() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let writes = writes_over(&seam);
    let krusty = EntityId("person:krusty".into());
    let bart = EntityId("person:bart".into());
    writes
        .add_entity(NewEntity::new(krusty.clone(), "Krusty", "fixture"))
        .await
        .expect("the thing commits");
    let before = batches_in(&log).await;

    let moved = writes
        .rename_entity(
            &krusty,
            &bart,
            None,
            jiff::civil::date(2026, 11, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename commits");

    let jojobot_domain::memory::Guarded::Written(entity) = moved else {
        panic!("the rename is admitted: {moved:?}");
    };
    assert_eq!(entity.id, bart);
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert!(listed.iter().any(|row| row.id == bart));
    assert!(
        !listed.iter().any(|row| row.id == krusty),
        "the thing no longer wears the old handle"
    );
    assert_eq!(batches_in(&log).await, before + 1);
}

/// **A rename onto a name the guard blocks is a block and appends nothing.**
#[tokio::test]
async fn rename_entity_through_the_writes_handle_blocks_a_near_name_and_appends_nothing() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writes = writes_over(&seam);
    for (handle, name) in [
        ("person:homer-simpson", "Homer Simpson"),
        ("person:krusty", "Krusty"),
    ] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .expect("the thing commits");
    }
    let before = batches_in(&log).await;

    let moved = writes
        .rename_entity(
            &EntityId("person:krusty".into()),
            &EntityId("person:homer".into()),
            None,
            jiff::civil::date(2026, 11, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("a block is an answer");

    assert!(
        matches!(moved, jojobot_domain::memory::Guarded::Blocked { .. }),
        "{moved:?}"
    );
    assert_eq!(batches_in(&log).await, before, "a block appends nothing");
}

/// **A merge that changes the spec of a bot request carries its number.** The note
/// folded into the request holds a spec key, so the merge raises the generation, and
/// the claim that carries the number is written in the batch of the merge.
#[tokio::test]
async fn merge_into_a_bot_request_numbers_the_generation_in_its_own_batch() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::memory::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    for (handle, badge) in [
        ("bot-request:contract-request-ask", "badge-1"),
        ("topic:contract-docket", "badge-2"),
        ("bot:homer", "badge-3"),
        ("bot:marge", "badge-4"),
    ] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let (request, note, manager) = (
        EntityId("bot-request:contract-request-ask".into()),
        EntityId("topic:contract-docket".into()),
        EntityId("bot:homer".into()),
    );
    let day = jiff::civil::date(2026, 10, 4);
    let stating = |subject: &EntityId, pairs: &[(&str, &str)], words: &str| {
        let mut fact = NewFact::about(subject.clone(), words, day);
        fact.fields = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    };
    let mut reports = NewFact::about(EntityId("bot:marge".into()), "reports to the manager", day);
    reports.fields = [(
        jojobot_domain::memory::REPORTS_TO.to_string(),
        manager.to_string(),
    )]
    .into();
    reports.sets = reports.fields.keys().cloned().collect();
    writes
        .capture(reports)
        .await
        .expect("captured")
        .written()
        .expect("admitted");
    let mut spec = stating(
        &request,
        &[
            (TARGET_BOT, "bot:marge"),
            (DESIRED, "running"),
            (GENERATION, "1"),
        ],
        "a spec",
    );
    spec.derived.insert(GENERATION.to_string());
    writes
        .capture(spec)
        .await
        .expect("captured")
        .written()
        .expect("admitted");
    writes
        .capture(stating(&note, &[(MODEL, "model-b")], "a model"))
        .await
        .expect("captured")
        .written()
        .expect("admitted");
    let before = log
        .read_from(Position(0), 20)
        .await
        .expect("the log reads")
        .len();

    writes
        .merge(&note, &request, None, day, &manager, None)
        .await
        .expect("the merge commits");

    let held = reads.fields(&request).await.expect("the State reads");
    assert_eq!(
        held.get(GENERATION).map(String::as_str),
        Some("2"),
        "the merge raised the generation: {held:?}"
    );
    assert_eq!(held.get(MODEL).map(String::as_str), Some("model-b"));
    let served = reads.recall(&request).await.expect("the State reads");
    let numbering = served
        .iter()
        .filter(|fact| fact.fields.contains_key(GENERATION))
        .count();
    assert_eq!(
        numbering, 2,
        "the spec claim and the claim the merge writes to carry the number: {served:?}"
    );
    let after = log
        .read_from(Position(0), 20)
        .await
        .expect("the log reads")
        .len();
    assert_eq!(after, before + 1, "the merge and its number are one batch");
}

/// **Two lists merge through `Writes` and each keeps its own order.** The entries of
/// the survivor come first, then the entries of the folded list in theirs, as the
/// places the merge decides over the State.
#[tokio::test]
async fn merge_of_two_lists_keeps_each_order_through_the_writes_handle() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::memory::{Provenance, document, entries};

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    let (into, away) = (
        EntityId("list:packing".into()),
        EntityId("list:rotation".into()),
    );
    for (handle, badge) in [(&into, "badge-1"), (&away, "badge-2")] {
        seam.submit(vec![], creating(&seam, handle.as_str(), badge), at(1))
            .await
            .expect("the list commits");
    }
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    );
    let day = jiff::civil::date(2026, 10, 16);
    for (list, texts) in [
        (&into, ["tent", "stove", "lantern"]),
        (&away, ["letter", "bread", "bins"]),
    ] {
        let keys = jojobot_domain::memory::order::spread(None, None, texts.len()).expect("room");
        for (text, key) in texts.into_iter().zip(keys) {
            let mut entry = NewFact::about(list.clone(), text, day);
            entry.provenance = Provenance::Testimony;
            entry.fields = [(document::ORDER.to_string(), key)].into_iter().collect();
            writes
                .capture(entry)
                .await
                .expect("captured")
                .written()
                .expect("admitted");
        }
    }

    writes
        .merge(
            &away,
            &into,
            Some("one list under two names"),
            day,
            &EntityId("bot:homer".into()),
            None,
        )
        .await
        .expect("the lists merge");

    let served = reads.recall(&into).await.expect("the State reads");
    let words: Vec<&str> = entries::open_entries(&served)
        .into_iter()
        .map(|fact| fact.content.as_str())
        .collect();
    assert_eq!(
        words,
        ["tent", "stove", "lantern", "letter", "bread", "bins"],
        "the survivor entries, then the folded list entries in their own order"
    );
}

/// **A merge reads the bot of each run behind the duplicate's claims.** The thought on
/// the duplicate was written in a run of a third bot, so it takes no seat in the
/// survivor's room, which holds none. A merge that read no run would count it and be
/// refused.
#[tokio::test]
async fn merge_reads_the_bots_of_the_runs_behind_the_duplicate() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::log::command::Log;
    use jojobot_domain::memory::{Edge, EdgeShape};

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    for (handle, badge) in [
        ("bot:otto", "badge-0"),
        ("bot:lisa", "badge-1"),
        ("bot:marge", "badge-2"),
    ] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let port = Arc::new(crate::ledger_seam::SeamPort(seam.clone()));
    let writes = Writes::over_log(port.clone(), Clock::Real);
    let (lisa, marge) = (EntityId("bot:lisa".into()), EntityId("bot:marge".into()));
    let day = jiff::civil::date(2026, 11, 1);
    let mut ceiling = NewFact::about(lisa.clone(), "room for none", day);
    ceiling.fields = [("thought_capacity".to_string(), "0".to_string())].into();
    ceiling.sets = ["thought_capacity".to_string()].into();
    let mut thought = NewFact::about(marge.clone(), "likes jazz", day);
    thought.session = Some("run-one".into());
    thought.edge = Some(Edge::new(EdgeShape::Connection, lisa.clone()));
    for claim in [ceiling, thought] {
        writes
            .capture(claim)
            .await
            .expect("captured")
            .written()
            .expect("admitted");
    }
    // The run starts after the claim was written, so the claim's first writer names no
    // bot and only the sessions State can.
    crate::testing::start_run_over(Log::new(port, "sessions"), "run-one", "bot:otto").await;

    writes
        .merge(
            &marge,
            &lisa,
            None,
            day,
            &EntityId("bot:homer".into()),
            None,
        )
        .await
        .expect("the merge commits");
}

/// **The merge of a role clears the heartbeat home of the folded role, after the
/// append.** The survivor does not keep the renewal of the duplicate, so the home is
/// told once to clear the key the folded role is filed under.
#[tokio::test]
async fn merge_of_a_role_clears_the_heartbeat_home_of_the_folded_role() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    for (handle, badge, parent) in [
        ("bot:homer", "badge-b", None),
        ("role:alpha", "badge-1", Some("bot:homer")),
        ("role:beta", "badge-2", Some("bot:homer")),
    ] {
        seam.submit(vec![], creating_under(&seam, handle, badge, parent), at(1))
            .await
            .expect("the thing commits");
    }
    let home = Arc::new(HomeDouble::default());
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    )
    .with_lease_home(home.clone());

    writes
        .merge(
            &EntityId("role:beta".into()),
            &EntityId("role:alpha".into()),
            None,
            jiff::civil::date(2026, 11, 2),
            &EntityId("bot:homer".into()),
            None,
        )
        .await
        .expect("the merge commits");

    assert_eq!(home.told(), ["clear:badge-2"]);
}

/// **A merge the State refuses tells the home nothing**: the home is touched only for a
/// batch that was appended.
#[tokio::test]
async fn a_refused_merge_of_a_role_tells_the_heartbeat_home_nothing() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit(vec![], creating(&seam, "role:alpha", "badge-1"), at(1))
        .await
        .expect("the thing commits");
    let home = Arc::new(HomeDouble::default());
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    )
    .with_lease_home(home.clone());
    let alpha = EntityId("role:alpha".into());

    let refused = writes
        .merge(
            &alpha,
            &alpha,
            None,
            jiff::civil::date(2026, 11, 2),
            &EntityId("bot:homer".into()),
            None,
        )
        .await;

    assert!(refused.is_err(), "{refused:?}");
    assert!(home.told().is_empty());
}

/// **A merge whose answer was lost leaves the folded role's row in the home, and the
/// survivor is not served as renewed from it after a reboot.** The row is filed under
/// the key of the folded role, which a rebuilt State reads as the survivor: the load
/// drops a row whose key is a folded thing.
#[tokio::test]
async fn a_row_of_a_folded_role_is_not_served_as_the_survivors_renewal_after_a_reboot() {
    let (writes, _reads, seam, log, home) = writes_over_a_role().await;
    let beta = creating_under(&seam, "role:beta", "badge-2", Some("bot:homer"));
    seam.submit(vec![], beta, at(3))
        .await
        .expect("the folded role commits");
    writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    // The folded role renewed later than the survivor claimed.
    home.keep_row(&EntityId("badge-2".into()), "2026-11-25T05:00:00Z");

    log.inject(Fault::LostAcknowledgement).await;
    let lost = writes
        .merge(
            &EntityId("role:beta".into()),
            &EntityId("role:alpha".into()),
            None,
            jiff::civil::date(2026, 11, 25),
            &EntityId("bot:homer".into()),
            None,
        )
        .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert_eq!(
        home.rows().len(),
        1,
        "the merge told the home nothing, so the row is still there: {:?}",
        home.told()
    );

    let after = rebooted(&log, &home).await;
    assert_eq!(
        served_moment(&after).await,
        "2026-11-25T01:00:00Z",
        "the survivor is served from its own claim, not from the folded role's row"
    );
}

/// **The number a merge writes rides on the account of the fold, dated by the day the
/// caller names.** The caller's day is its own zone's: late in the evening west of UTC it
/// is not the UTC day of the batch, and the seam makes no claim of its own dated by that
/// day for the number of a merge.
#[tokio::test]
async fn a_merge_numbers_the_generation_on_its_account_dated_by_the_callers_day() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::memory::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);
    for (handle, badge) in [
        ("bot-request:contract-request-ask", "badge-1"),
        ("topic:contract-docket", "badge-2"),
        ("bot:homer", "badge-3"),
        ("bot:marge", "badge-4"),
    ] {
        seam.submit(vec![], creating(&seam, handle, badge), at(1))
            .await
            .expect("the thing commits");
    }
    let (request, note, manager) = (
        EntityId("bot-request:contract-request-ask".into()),
        EntityId("topic:contract-docket".into()),
        EntityId("bot:homer".into()),
    );
    // The caller's evening is the 4th in its zone; the batch's moment is the 5th in UTC.
    let callers_day = jiff::civil::date(2026, 10, 4);
    let batch_day = jiff::civil::date(2026, 10, 5);
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::stating(batch_day),
    );
    let stating = |subject: &EntityId, pairs: &[(&str, &str)], words: &str| {
        let mut fact = NewFact::about(subject.clone(), words, callers_day);
        fact.fields = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        fact
    };
    let mut reports = NewFact::about(
        EntityId("bot:marge".into()),
        "reports to the manager",
        callers_day,
    );
    reports.fields = [(
        jojobot_domain::memory::REPORTS_TO.to_string(),
        manager.to_string(),
    )]
    .into();
    reports.sets = reports.fields.keys().cloned().collect();
    writes
        .capture(reports)
        .await
        .expect("captured")
        .written()
        .expect("admitted");
    let mut spec = stating(
        &request,
        &[
            (TARGET_BOT, "bot:marge"),
            (DESIRED, "running"),
            (GENERATION, "1"),
        ],
        "a spec",
    );
    spec.derived.insert(GENERATION.to_string());
    writes
        .capture(spec)
        .await
        .expect("captured")
        .written()
        .expect("admitted");
    writes
        .capture(stating(&note, &[(MODEL, "model-b")], "a model"))
        .await
        .expect("captured")
        .written()
        .expect("admitted");

    let merged = writes
        .merge(&note, &request, None, callers_day, &manager, None)
        .await
        .expect("the merge commits");

    assert_eq!(merged.record.recorded_at, callers_day, "the account");
    let served = reads.recall(&request).await.expect("the State reads");
    let numbered: Vec<_> = served
        .iter()
        .filter(|fact| {
            fact.fields
                .get(GENERATION)
                .is_some_and(|number| number == "2")
        })
        .collect();
    assert_eq!(
        numbered.len(),
        1,
        "one claim carries the number: {served:?}"
    );
    assert_eq!(numbered[0].id, merged.record.id, "it is the account");
    assert!(
        served.iter().all(|fact| fact.recorded_at != batch_day),
        "no claim is dated by the day of the batch: {served:?}"
    );
}

/// **A retraction of a role's claim goes through the log, with no `Memory` port behind
/// the handle.** A claim of the role that holds no lease lands as one batch and leaves
/// the heartbeat home as it was. The claim of the seat is refused by the role guard
/// before anything is appended, so the home is told nothing for it.
#[tokio::test]
async fn a_retraction_of_a_role_claim_goes_through_the_log() {
    let (writes, _reads, _seam, log, home) = writes_over_a_role().await;
    let seat = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    let day = jiff::civil::date(2026, 11, 25);
    let note = writes
        .capture(NewFact::about(
            EntityId("role:alpha".into()),
            "was handed over by mail",
            day,
        ))
        .await
        .expect("the note answers")
        .written()
        .expect("nothing blocks it");
    let batches = || async {
        log.read_from(Position(0), 50)
            .await
            .expect("the log reads")
            .len()
    };
    let (before, told) = (batches().await, home.told());

    writes
        .retract(
            &note.address(),
            Some("it did not happen"),
            day,
            &EntityId("bot:homer".into()),
            None,
        )
        .await
        .expect("the retraction of an ordinary claim of a role lands");
    assert_eq!(batches().await, before + 1, "one batch of the log");
    assert_eq!(
        home.told(),
        told,
        "a claim that holds no lease tells the home nothing"
    );

    let refused = writes
        .retract(
            &seat.address(),
            Some("trying to clear the way"),
            day,
            &EntityId("bot:homer".into()),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::RoleFieldGuarded { .. })),
        "{refused:?}"
    );
    assert_eq!(batches().await, before + 1, "the refusal appended nothing");
    assert_eq!(home.told(), told, "the refusal told the home nothing");
}

/// A port that gives way before it settles and before it submits, so two verbs started
/// together both read the State before either one has committed. It is the interleaving
/// two calls make when a verb waits for the store, made certain.
struct GivesWay(crate::ledger_seam::SeamPort);

impl jojobot_domain::log::claims::ClaimsLender for GivesWay {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(&self.0, read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for GivesWay {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(&self.0, read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for GivesWay {
    async fn settle(&self) -> Result<(), MemoryError> {
        tokio::task::yield_now().await;
        self.0.settle().await
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        tokio::task::yield_now().await;
        self.0.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.0.app_attempt(key)
    }
}

/// **Two claims of one role made at once are decided one after the other**, so the
/// second one sees the first: exactly one takes the seat. Today nothing puts a verb's
/// settle, decision and append in the writer's queue, so both decide over the State that
/// holds no holder and both land, and the later one takes the seat from the first.
///
/// The handle runs its verbs in the queue of a writer. Without that runner this case
/// fails: both claims land, with one label, and the later one takes the seat from the
/// first (watched red at 824fe4b02, before the runner existed).
#[tokio::test]
async fn two_claims_of_one_role_made_at_once_are_decided_one_after_the_other() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let (_plain, _reads, seam, _log, home) = writes_over_a_role().await;
    let writes = Writes::over_log(
        Arc::new(GivesWay(crate::ledger_seam::SeamPort(seam.clone()))),
        Clock::Real,
    )
    .with_lease_home(home)
    .serialised_by(crate::writer::Writer::default().serial());
    // Both claims carry the moment of now, so the first one's lease is live when the
    // second is decided.
    let now = jiff::Timestamp::now().to_string();

    let (alpha, beta) = tokio::join!(
        writes.capture(a_claim_of_the_role("alpha", &now)),
        writes.capture(a_claim_of_the_role("beta", &now)),
    );

    let landed = [&alpha, &beta]
        .into_iter()
        .filter(|outcome| matches!(outcome, Ok(jojobot_domain::memory::Guarded::Written(_))))
        .count();
    assert_eq!(
        landed, 1,
        "the second claim sees the first and is refused: alpha {alpha:?}, beta {beta:?}"
    );
}

/// **A verb run in the writer's queue still carries the call's id**: the queue restores
/// the task-local request of the caller in the work, so the receipt is spent in the
/// batch of the write, and a second call under the same id is a conflict.
#[tokio::test]
async fn a_verb_run_in_the_writers_queue_spends_the_id_of_its_call() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;
    use jojobot_domain::request;

    let (_plain, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let writes = Writes::over_log(
        Arc::new(crate::ledger_seam::SeamPort(seam.clone())),
        Clock::Real,
    )
    .serialised_by(crate::writer::Writer::default().serial());
    let day = jiff::civil::date(2026, 11, 1);

    let scope = a_call("alpha");
    request::within(
        scope.clone(),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes donuts", day))
                .await
        }),
    )
    .await
    .expect("the capture answers")
    .written()
    .expect("nothing blocks it");

    assert!(
        scope.was_spent(),
        "the call's id is spent through the queue"
    );
    assert!(
        landed_under_alpha(&seam).is_some(),
        "the ledger holds the id"
    );
    let again = request::within(
        a_call("alpha"),
        request::armed(async {
            writes
                .capture(NewFact::about(homer.clone(), "likes pearls", day))
                .await
        }),
    )
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second capture under a spent id is a conflict: {again:?}"
    );
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(batches.len(), 4, "the refused capture appended nothing");
}

/// **A seam started again over the same log, with the renewals the home still holds laid
/// over its State**, as the boot does: the State is rebuilt from the log and the rows of
/// the heartbeat home are loaded after it.
async fn rebooted(log: &InMemoryLog, home: &HomeDouble) -> Arc<Seam> {
    let seam = Seam::over(Arc::new(log.clone()))
        .await
        .expect("the seam opens over the log again");
    let rows = home.rows();
    assert!(
        seam.lend(&mut |state| {
            // The rows are filed under the key of the thing; the State binds a renewal
            // to the spelling the thing answers to, so a row is loaded under its handle.
            state.load_leases(
                rows.iter()
                    .map(|(key, moment, kept_at)| (key.as_str(), moment.as_str(), *kept_at, None)),
            )
        }),
        "the State answers"
    );
    seam
}

/// The moment the State serves as the lease of `role:alpha`.
async fn served_moment(seam: &Arc<Seam>) -> String {
    reads_of(seam)
        .fields(&EntityId("role:alpha".into()))
        .await
        .expect("the State reads")
        .get(jojobot_domain::session::ROLE_CLAIMED_AT)
        .cloned()
        .expect("the role holds a moment")
}

fn the_engine() -> job::CaptureJob {
    jojobot_domain::log::claims::capture_write::jobless_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ))
}

/// **A renewal the home still holds for a holder who has since given the seat up is not
/// served after a reboot.** The clear of the home failed for the release and for the next
/// claim, so the row of the previous holder is still there when the State is rebuilt: the
/// newer write of the moment in the log wins over it.
#[tokio::test]
async fn the_stale_renewal_of_a_previous_holder_is_not_served_after_a_reboot() {
    use jojobot_domain::session::role_write::RoleWrite;

    let (writes, _reads, _seam, log, home) = writes_over_a_role().await;
    let first = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    writes
        .update_fact(
            &first.address(),
            RoleWrite::Renew {
                claimant: "alpha",
                at: "2026-11-25T01:30:00Z".parse().expect("a moment"),
            }
            .patch("alpha"),
            &EntityId("bot:homer".into()),
        )
        .await
        .expect("the renewal answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(
        home.rows().len(),
        1,
        "the renewal is kept in the home: {:?}",
        home.told()
    );

    // The home can no longer be cleared: the release and the next claim leave the row.
    home.clear_fails
        .store(true, std::sync::atomic::Ordering::SeqCst);
    Box::pin(job::within(
        the_engine(),
        writes.update_fact(
            &first.address(),
            RoleWrite::Release { claimant: "alpha" }.patch("alpha"),
            &EntityId("bot:homer".into()),
        ),
    ))
    .await
    .expect("the release answers")
    .written()
    .expect("nothing blocks it");
    writes
        .capture(a_claim_of_the_role("beta", "2026-11-25T02:00:00Z"))
        .await
        .expect("the claim answers although the home failed")
        .written()
        .expect("nothing blocks it");
    assert_eq!(
        home.rows()[0].1,
        "2026-11-25T01:30:00Z",
        "the row of the previous holder is still in the home"
    );

    let after = rebooted(&log, &home).await;

    assert_eq!(
        served_moment(&after).await,
        "2026-11-25T02:00:00Z",
        "the claim written after the renewal is served, not the stale renewal"
    );
}

/// **A renewal that carries more than the lease is kept in the home after its batch
/// landed**, and the State serves its moment before and after a reboot.
#[tokio::test]
async fn a_renewal_that_carries_more_than_the_lease_is_kept_in_the_home_after_it_landed() {
    use jojobot_domain::session::role_write::RoleWrite;

    let (writes, _reads, seam, log, home) = writes_over_a_role().await;
    let first = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");

    let mut renewal = RoleWrite::Renew {
        claimant: "alpha",
        at: "2026-11-25T01:30:00Z".parse().expect("a moment"),
    }
    .patch("alpha");
    renewal.content = Some("alpha renews and says so".into());
    Box::pin(job::within(
        the_engine(),
        writes.update_fact(&first.address(), renewal, &EntityId("bot:homer".into())),
    ))
    .await
    .expect("the renewal answers")
    .written()
    .expect("nothing blocks it");

    assert!(
        home.told()
            .contains(&"keep:badge-r:2026-11-25T01:30:00Z".to_string()),
        "the batch landed, so the home keeps the renewal: {:?}",
        home.told()
    );
    assert_eq!(served_moment(&seam).await, "2026-11-25T01:30:00Z");
    let after = rebooted(&log, &home).await;
    assert_eq!(served_moment(&after).await, "2026-11-25T01:30:00Z");
}

/// **A home that cannot keep that renewal does not fail the call and does not lose the
/// moment**: the log holds the write of the moment, so it is served before and after a
/// reboot with no row in the home.
#[tokio::test]
async fn a_renewal_that_carries_more_than_the_lease_survives_a_home_that_cannot_keep_it() {
    use jojobot_domain::session::role_write::RoleWrite;

    let (writes, _reads, seam, log, home) = writes_over_a_role().await;
    let first = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    home.keep_fails
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let mut renewal = RoleWrite::Renew {
        claimant: "alpha",
        at: "2026-11-25T01:30:00Z".parse().expect("a moment"),
    }
    .patch("alpha");
    renewal.content = Some("alpha renews and says so".into());
    Box::pin(job::within(
        the_engine(),
        writes.update_fact(&first.address(), renewal, &EntityId("bot:homer".into())),
    ))
    .await
    .expect("the call answers although the home failed")
    .written()
    .expect("nothing blocks it");

    assert!(home.rows().is_empty(), "no row was kept");
    assert_eq!(served_moment(&seam).await, "2026-11-25T01:30:00Z");
    let after = rebooted(&log, &home).await;
    assert_eq!(
        served_moment(&after).await,
        "2026-11-25T01:30:00Z",
        "the moment is in the log, so a reboot serves it with no row"
    );
}

/// A port that says it has to run in the writer's queue and counts what a verb asks of it.
struct NeedsTheWriter {
    inner: crate::ledger_seam::SeamPort,
    asked: std::sync::atomic::AtomicUsize,
}

impl NeedsTheWriter {
    fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl jojobot_domain::log::claims::ClaimsLender for NeedsTheWriter {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        jojobot_domain::log::claims::ClaimsLender::lend(&self.inner, read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for NeedsTheWriter {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        jojobot_domain::log::projection::FamilyLender::lend(&self.inner, read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for NeedsTheWriter {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        true
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.inner.app_attempt(key)
    }
}

/// **A handle over a port that has to run in the writer's queue, built with no runner,
/// refuses its first verb and asks the port nothing.** Over the real store such a verb
/// would be refused from inside the store with an error about a job; here it is refused
/// by the handle that was built wrongly. With the runner the same handle writes.
#[tokio::test]
async fn a_handle_that_needs_the_writer_and_has_no_runner_refuses_its_first_verb() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let (_plain, seam, log, homer) = writes_with_a_bot_and_homer().await;
    let port = Arc::new(NeedsTheWriter {
        inner: crate::ledger_seam::SeamPort(seam.clone()),
        asked: Default::default(),
    });
    let day = jiff::civil::date(2026, 11, 1);

    let bare = Writes::over_log(port.clone(), Clock::Real);
    let refused = bare
        .capture(NewFact::about(homer.clone(), "likes donuts", day))
        .await;

    assert!(matches!(refused, Err(MemoryError::Store(_))), "{refused:?}");
    assert_eq!(port.asked(), 0, "the port was asked nothing");
    let batches = log.read_from(Position(0), 10).await.expect("the log reads");
    assert_eq!(
        batches.len(),
        3,
        "the import, the bot and the thing: nothing more"
    );

    let run = Writes::over_log(port.clone(), Clock::Real)
        .serialised_by(crate::writer::Writer::default().serial());
    run.capture(NewFact::about(homer, "likes donuts", day))
        .await
        .expect("the capture answers")
        .written()
        .expect("with the runner the handle writes");
    assert!(port.asked() > 0, "the port was used");
}

/// A layer that follows the log, recording what each landed write told it.
#[derive(Default)]
struct Told(std::sync::Mutex<Vec<(String, Vec<String>, bool)>>);

impl Told {
    fn all(&self) -> Vec<(String, Vec<String>, bool)> {
        self.0.lock().expect("the list").clone()
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::AfterAppend for Told {
    async fn landed(&self, landed: &jojobot_domain::log::claims::Landed) {
        self.0.lock().expect("the list").push((
            landed.verb.to_string(),
            landed.touched.iter().map(ToString::to_string).collect(),
            landed.names_changed,
        ));
    }
}

/// **A plain renewal of a role's lease appends nothing and still tells the layers that
/// follow the log**: the thing it touched is the role, and no handle moved. The stack
/// before the log path published a renewal and counted it, so the generation a reader of
/// the write summary serves and the index of search move for it.
#[tokio::test]
async fn a_plain_renewal_that_appends_nothing_still_tells_the_layers_that_follow_the_log() {
    use jojobot_domain::session::role_write::RoleWrite;

    let (writes, _reads, _seam, _log, home) = writes_over_a_role().await;
    let told = Arc::new(Told::default());
    let writes = writes.with_after_append(told.clone());
    let first = writes
        .capture(a_claim_of_the_role("alpha", "2026-11-25T01:00:00Z"))
        .await
        .expect("the claim answers")
        .written()
        .expect("nothing blocks it");
    let before = told.all().len();

    writes
        .update_fact(
            &first.address(),
            RoleWrite::Renew {
                claimant: "alpha",
                at: "2026-11-25T01:30:00Z".parse().expect("a moment"),
            }
            .patch("alpha"),
            &EntityId("bot:homer".into()),
        )
        .await
        .expect("the renewal answers")
        .written()
        .expect("nothing blocks it");

    assert!(
        home.told()
            .contains(&"keep_in_place:badge-r:2026-11-25T01:30:00Z".to_string()),
        "the renewal was kept in place and appended nothing: {:?}",
        home.told()
    );
    let told = told.all();
    assert_eq!(
        told.len(),
        before + 1,
        "the renewal told the layers once: {told:?}"
    );
    assert_eq!(
        told.last().expect("a landed write"),
        &(
            "update_fact".to_string(),
            vec!["role:alpha".to_string()],
            false
        )
    );
}

/// **Two merges into one survivor made at once are decided one after the other**, so the
/// second sees what the first wrote. Each merge writes an account claim on the survivor and
/// names it by the next label the survivor holds; decided over the same State both would
/// take one label. The port gives way before it settles and before it submits, so both
/// merges read the State before either has committed unless the handle runs them in the
/// writer's queue.
#[tokio::test]
async fn two_merges_into_one_survivor_made_at_once_are_decided_one_after_the_other() {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let (_plain, seam, _log, homer) = writes_with_a_bot_and_homer().await;
    for (handle, badge) in [("person:marge", "badge-m"), ("person:lisa", "badge-l")] {
        seam.submit(vec![], creating(&seam, handle, badge), at(3))
            .await
            .expect("the thing commits");
    }
    let writes = Writes::over_log(
        Arc::new(GivesWay(crate::ledger_seam::SeamPort(seam.clone()))),
        Clock::Real,
    )
    .serialised_by(crate::writer::Writer::default().serial());
    let caller = EntityId("bot:homer".into());
    let day = jiff::civil::date(2026, 11, 25);

    let merging = |duplicate: &str| {
        let (writes, caller, homer) = (writes.clone(), caller.clone(), homer.clone());
        let duplicate = EntityId(duplicate.into());
        async move {
            writes
                .merge(&duplicate, &homer, None, day, &caller, None)
                .await
        }
    };
    let (first, second) = tokio::join!(
        Box::pin(merging("person:marge")),
        Box::pin(merging("person:lisa")),
    );
    first.expect("the first merge answers");
    second.expect("the second merge answers");

    let held = reads_of(&seam)
        .recall(&homer)
        .await
        .expect("the State reads");
    let mut labels: Vec<String> = held.iter().map(|fact| fact.id.0.clone()).collect();
    let all = labels.len();
    labels.sort();
    labels.dedup();
    assert_eq!(
        labels.len(),
        all,
        "no two claims of the survivor share a label: {held:?}"
    );
    assert!(
        all >= 2,
        "each merge wrote its account on the survivor: {held:?}"
    );
}
