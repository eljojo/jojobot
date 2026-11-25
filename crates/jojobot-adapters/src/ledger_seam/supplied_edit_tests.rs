//! **An edit of a record the build supplies, through `Writes` over the seam's port.** The
//! operator's name and aliases are stored as one claim's settings on the record (rule 508), so
//! the edit is a claim write decided over the claims State: no `Memory` stands behind the handle
//! and nothing else could have written it.

use jiff::civil::date;
use jojobot_domain::log::claims::import::{SuppliedRow, live, reconcile_supply_list};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, EntityPatch, Guarded, NewFact};

use super::Seam;
use super::fixtures::at;
use super::logstore_tests::{reads_of, writes_with_a_bot_and_homer};

fn alpha() -> EntityId {
    EntityId("view:alpha".into())
}

/// The seam of `writes_with_a_bot_and_homer`, with one supplied record in its log.
async fn with_a_supplied_record() -> (
    jojobot_domain::log::claims::Writes,
    std::sync::Arc<Seam>,
    InMemoryLog,
) {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    let row = SuppliedRow {
        handle: "view:alpha".into(),
        first_handle: "view:alpha".into(),
        kind: "view".into(),
        name: "Alpha".into(),
        source: "shipped".into(),
    };
    let events = seam.read_claims(|state| reconcile_supply_list(state, &[row], date(2026, 4, 1)));
    seam.submit(
        vec![],
        events
            .into_iter()
            .map(|event| live(event.payload, at(3), None))
            .collect(),
        at(3),
    )
    .await
    .expect("the supply lands");
    (writes, seam, log)
}

async fn batches(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// **The operator's name is a claim write**: the record reads back under it, its source stays
/// the build's, and the edit is one append.
#[tokio::test]
async fn an_edit_of_a_supplied_record_writes_the_operators_name() {
    let (writes, seam, log) = with_a_supplied_record().await;
    let reads = reads_of(&seam);
    let before = batches(&log).await;

    let edited = writes
        .update_entity(
            &alpha(),
            EntityPatch {
                name: Some("Alpha weekly".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the edit answers");

    let Guarded::Written(entity) = edited else {
        panic!("the edit is admitted: {edited:?}");
    };
    assert_eq!(entity.name, "Alpha weekly");
    assert_eq!(entity.source, "shipped", "the source stays the build's");
    assert_eq!(batches(&log).await, before + 1, "one append");
    let listed = reads.list_entities(None).await.expect("the State reads");
    assert!(
        listed
            .iter()
            .any(|row| row.id == alpha() && row.name == "Alpha weekly"),
        "the listing serves the operator's name"
    );
}

/// **An edit of the build's own source is blocked and writes nothing.**
#[tokio::test]
async fn an_edit_of_the_source_of_a_supplied_record_is_blocked() {
    let (writes, _seam, log) = with_a_supplied_record().await;
    let before = batches(&log).await;

    let edited = writes
        .update_entity(
            &alpha(),
            EntityPatch {
                source: Some("mine".into()),
                ..Default::default()
            },
        )
        .await
        .expect("a block is an answer");

    assert!(matches!(edited, Guarded::Blocked { .. }), "{edited:?}");
    assert_eq!(batches(&log).await, before);
}

/// **An edit with a claim writes the operator's name and the claim as one claim.**
#[tokio::test]
async fn an_edit_of_a_supplied_record_with_a_claim_writes_both_in_one_append() {
    let (writes, _seam, log) = with_a_supplied_record().await;
    let before = batches(&log).await;

    let written = writes
        .update_entity_with_claim(
            &alpha(),
            EntityPatch {
                name: Some("Alpha weekly".into()),
                ..Default::default()
            },
            NewFact::about(alpha(), "Runs on Mondays.", date(2026, 4, 2)),
        )
        .await
        .expect("the write answers");

    let Guarded::Written((entity, fact)) = written else {
        panic!("the write is admitted: {written:?}");
    };
    assert_eq!(entity.name, "Alpha weekly");
    assert_eq!(fact.content, "Runs on Mondays.");
    assert_eq!(batches(&log).await, before + 1, "one append");
}

/// **A claim sent with an edit that names no label is the claim alone**, and the record is
/// answered as the State lists it.
#[tokio::test]
async fn a_claim_beside_an_edit_that_names_no_label_is_the_claim_alone() {
    let (writes, _seam, log) = with_a_supplied_record().await;
    let before = batches(&log).await;

    let written = writes
        .update_entity_with_claim(
            &alpha(),
            EntityPatch::default(),
            NewFact::about(alpha(), "Runs on Mondays.", date(2026, 4, 2)),
        )
        .await
        .expect("the write answers");

    let Guarded::Written((entity, fact)) = written else {
        panic!("the write is admitted: {written:?}");
    };
    assert_eq!(entity.name, "Alpha");
    assert_eq!(fact.content, "Runs on Mondays.");
    assert_eq!(batches(&log).await, before + 1);
}
