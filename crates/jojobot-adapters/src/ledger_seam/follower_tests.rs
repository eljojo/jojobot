//! **A served stack over the log alone**: `Writes` over a seam and the follower as the layer
//! that follows it. The subscribers of the writer are told by the follower and by nothing else,
//! and a search finds what landed.

use jojobot_domain::testing::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::search::{Hit, SearchQuery};
use jojobot_domain::memory::{EntityId, NewEntity};

use super::logstore_tests::booted;
use crate::served_state::ServedState;
use crate::writer::Writer;
use crate::writer::publish::{Change, Subscriber};

/// How many changes that name a thing the writer published.
#[derive(Default)]
struct Told(AtomicUsize);

impl Told {
    fn times(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl Subscriber for Told {
    async fn changed(&self, changes: &[Change]) {
        let named = changes
            .iter()
            .filter(
                |change| matches!(change, Change::Things { touched, .. } if !touched.is_empty()),
            )
            .count();
        self.0.fetch_add(named, Ordering::SeqCst);
    }
}

/// A stack over an in-memory log: the writes handle, the reads and what the writer told.
async fn stack(follow: bool) -> (Writes, Reads, Arc<Told>) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writer = Writer::holding(seam);
    let follower = ServedState::over(writer.clone());
    let reads = follower.reads();
    let mut writes = writer.writes(Clock::Real);
    if follow {
        writes = writes.watched_by(jojobot_domain::log::watch::Watched::by(Arc::new(follower)));
    }
    let told = Arc::new(Told::default());
    writer.subscribe_borrowed(Arc::downgrade(&told) as _);
    (writes, reads, told)
}

fn found(reads: &Reads, word: &str) -> Vec<String> {
    reads
        .search(&SearchQuery::text(word))
        .expect("the search answers")
        .hits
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
    let (writes, reads, told) = stack(true).await;

    writes
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Milhouse",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    assert!(
        found(&reads, "Milhouse").contains(&"person:marge".to_string()),
        "search finds what the log path wrote"
    );
    assert_eq!(told.times(), 1, "one write landed");
}

/// **A subscriber is told once for each write that lands, whichever verb wrote it, and not for a
/// read.** A write told twice makes a subscriber read the thing again for nothing, and a write
/// not told leaves it stale.
#[tokio::test]
async fn a_subscriber_is_told_once_for_each_write_and_not_for_a_read() {
    let (writes, reads, told) = stack(true).await;
    let milhouse = EntityId("person:milhouse".into());
    assert_eq!(told.times(), 0, "nothing was written yet");

    writes
        .add_entity(NewEntity::new(milhouse.clone(), "Milhouse", "fixture"))
        .await
        .expect("the thing commits");
    assert_eq!(told.times(), 1, "one add is one step");

    writes
        .capture(build_new_fact(
            milhouse.clone(),
            "wears glasses",
            jiff::civil::date(2026, 11, 1),
        ))
        .await
        .expect("the claim commits")
        .written()
        .expect("nothing blocks it");
    assert_eq!(told.times(), 2, "one capture is one more step");

    found(&reads, "glasses");
    assert_eq!(told.times(), 2, "a read moves nothing");
}

/// **Without the follower the subscribers are not told**, which is what the hook is for.
#[tokio::test]
async fn without_the_follower_the_subscribers_are_not_told() {
    let (writes, _reads, told) = stack(false).await;

    writes
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Milhouse",
            "fixture",
        ))
        .await
        .expect("the thing commits");

    assert_eq!(told.times(), 0);
}
