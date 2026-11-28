//! **A served stack over the log alone**: `Writes` over a seam, the follower as the layer that
//! follows it, and the search index over the State's reads. No memory port stands anywhere in
//! it, so a write that search finds was told to the index by the follower and by nothing else.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{ClaimsLender, Writes};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::search::{Hit, SearchQuery};
use jojobot_domain::memory::{EntityId, NewEntity};

use super::SeamPort;
use super::logstore_tests::booted;
use crate::follower::Follower;
use crate::search::{IndexedMemory, SearchViaPort};
use crate::writer::Writer;

/// A stack over an in-memory log: the writes handle, the index and the follower.
async fn stack(follow: bool) -> (Writes, Arc<IndexedMemory>, Follower) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writer = Writer::default();
    let follower = Follower::over_lender(writer.clone(), seam.clone() as Arc<dyn ClaimsLender>);
    let indexed = Arc::new(
        IndexedMemory::over_reads(follower.reads(), writer.clone()).expect("the index opens"),
    );
    indexed.rebuild().await.expect("the index fills");
    let mut writes =
        Writes::over_log(Arc::new(SeamPort(seam)), Clock::Real).serialised_by(writer.serial());
    if follow {
        writes = writes.with_after_append(Arc::new(follower.clone()));
    }
    (writes, indexed, follower)
}

async fn found(indexed: &Arc<IndexedMemory>, word: &str) -> Vec<String> {
    indexed
        .search_via_port(&SearchQuery::text(word))
        .await
        .expect("the search answers")
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        })
        .collect()
}

/// **A write of the log path is found by search**, with the follower as its only layer.
#[tokio::test]
async fn a_write_of_the_log_path_is_found_by_search_through_the_follower() {
    let (writes, indexed, follower) = stack(true).await;

    writes
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Milhouse",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    assert!(
        found(&indexed, "Milhouse")
            .await
            .contains(&"person:marge".to_string()),
        "search finds what the log path wrote"
    );
    assert_eq!(follower.generation(), 1, "one write landed");
}

/// **The freshness signal the index reads moves once for each write that lands, whichever verb
/// wrote it, and not for a read.** One add of a thing is one step and one capture about it is
/// one more, so a store that moved the signal twice for the first or not at all for the second
/// leaves the index stale or re-reading for nothing.
#[tokio::test]
async fn the_freshness_signal_moves_once_for_each_write_and_not_for_a_read() {
    let (writes, indexed, follower) = stack(true).await;
    let milhouse = EntityId("person:milhouse".into());
    assert_eq!(follower.generation(), 0, "nothing was written yet");

    writes
        .add_entity(NewEntity::new(milhouse.clone(), "Milhouse", "fixture"))
        .await
        .expect("the thing commits");
    assert_eq!(follower.generation(), 1, "one add is one step");

    writes
        .capture(jojobot_domain::memory::NewFact::about(
            milhouse.clone(),
            "wears glasses",
            jiff::civil::date(2026, 11, 1),
        ))
        .await
        .expect("the claim commits")
        .written()
        .expect("nothing blocks it");
    assert_eq!(follower.generation(), 2, "one capture is one more step");

    found(&indexed, "glasses").await;
    assert_eq!(follower.generation(), 2, "a read moves nothing");
}

/// **Without the follower the index is not told**, which is what the hook is for: the same
/// write is not found.
#[tokio::test]
async fn without_the_follower_the_write_is_not_found() {
    let (writes, indexed, follower) = stack(false).await;

    writes
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Milhouse",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    assert!(
        found(&indexed, "Milhouse").await.is_empty(),
        "an index nobody told does not hold the write"
    );
    assert_eq!(follower.generation(), 0);
}

/// **A follower's reads are held while its gate refuses, and answer once it allows.**
#[tokio::test]
async fn a_gated_follower_holds_its_reads_until_the_gate_allows() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let open = Arc::new(AtomicBool::new(false));
    let gate = open.clone();
    let follower = Follower::over_lender(Writer::default(), seam as Arc<dyn ClaimsLender>).gated(
        Arc::new(move || {
            if gate.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err(jojobot_domain::memory::MemoryError::Store(
                    "the rail is uncertain".into(),
                ))
            }
        }),
    );

    let held = follower.reads().declared_types().await;
    assert!(held.is_err(), "a read is held while the gate refuses");

    open.store(true, Ordering::SeqCst);
    follower
        .reads()
        .declared_types()
        .await
        .expect("a read answers once the gate allows");
}
