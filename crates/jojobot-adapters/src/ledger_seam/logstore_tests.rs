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

/// A seam over a log that already holds the completed claims import, as a booted store
/// does: a write that carries claims is refused until the log says so.
async fn booted(log: &InMemoryLog) -> Arc<Seam> {
    let import = SealedBatch::seal(
        BatchId("claims-import:0:0".into()),
        Position(0),
        at(0),
        REPRESENTATION_VERSION,
        vec![crate::claims_log::codec::encode(&event(
            ClaimEvent::ImportCompleted { events: 0 },
        ))],
    )
    .expect("a batch");
    log.append(Position(0), &import)
        .await
        .expect("the import appends");
    Seam::over(Arc::new(log.clone()), &[])
        .await
        .expect("the seam opens over the log")
}

fn reads_of(seam: &Arc<Seam>) -> Reads {
    Reads::new(
        seam.clone() as Arc<dyn ClaimsLender>,
        Arc::new(|| Ok::<(), MemoryError>(())),
    )
}

/// The events that create `handle`, decided over the State the seam holds.
fn creating(seam: &Seam, handle: &str, badge: &str) -> Vec<jojobot_domain::log::Event<ClaimEvent>> {
    let new = NewEntity::new(EntityId(handle.into()), handle, "fixture");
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
    kinds::load_shipped();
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
            request.door.measures = (job.measure)(state, &fact, &request);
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

/// **An append whose outcome is not known leaves the seam behind, and the next write
/// settles from the log before it builds.** The log took the first write and lost its
/// acknowledgement: the State has not seen it, a read answers without it, and the next
/// submit applies it first and then appends after it.
#[tokio::test]
async fn an_indeterminate_append_leaves_the_seam_behind_and_the_next_write_settles_first() {
    kinds::load_shipped();
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    log.inject(Fault::LostAcknowledgement).await;
    let lost = seam
        .submit(vec![], creating(&seam, "person:marge", "badge-1"), at(1))
        .await;
    assert!(matches!(lost, Err(LedgerError::Indeterminate)), "{lost:?}");
    assert!(seam.behind(), "the seam does not know the log's head");
    assert!(
        reads
            .list_entities(None)
            .await
            .expect("the State reads")
            .iter()
            .all(|entity| entity.id.as_str() != "person:marge"),
        "a read answers from the State as it was: the write is not applied until the log says so"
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

/// **The kind set a write is validated against is the State's**, with no store: empty
/// before the boot's reconcile, the shipped kinds after it.
#[tokio::test]
async fn a_write_is_validated_over_the_kind_set_the_state_holds() {
    kinds::load_shipped();
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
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

/// **A head that moved under the seam is read up to, and the write commits after it.**
/// Another appender took the next position: the seam's first append meets a conflict,
/// reads the tail, seals again at the new head and commits, once.
#[tokio::test]
async fn a_head_that_moved_under_the_seam_is_read_up_to_and_the_write_commits() {
    kinds::load_shipped();
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let reads = reads_of(&seam);

    let other = SealedBatch::seal(
        BatchId("another-appender".into()),
        Position(1),
        at(1),
        REPRESENTATION_VERSION,
        creating(&seam, "person:bart", "badge-9")
            .iter()
            .map(crate::claims_log::codec::encode)
            .collect(),
    )
    .expect("a batch");
    log.append(Position(1), &other)
        .await
        .expect("the other appender commits");

    seam.submit(vec![], creating(&seam, "person:lisa", "badge-2"), at(2))
        .await
        .expect("the write reads up to the moved head and commits");
    let handles: Vec<String> = reads
        .list_entities(None)
        .await
        .expect("the State reads")
        .into_iter()
        .map(|entity| entity.id.to_string())
        .collect();
    assert!(
        handles.contains(&"person:bart".to_string())
            && handles.contains(&"person:lisa".to_string()),
        "the other appender's write and this one are both held: {handles:?}"
    );
    assert_eq!(
        log.read_from(Position(0), 10)
            .await
            .expect("the log reads")
            .len(),
        3,
        "the import, the other appender's batch and this write: one append each"
    );
}
