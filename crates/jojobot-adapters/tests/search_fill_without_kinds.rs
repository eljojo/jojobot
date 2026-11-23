//! **A fill in a process that loaded no kinds is refused, and the index stays as it
//! was.** Such a process reads no thing, so the scan the fill would ingest is empty
//! by that fault and not by the corpus: ingesting it would empty an intact index.
//! The case is its own binary because the kind set belongs to the process, and a
//! case that empties it would take the kinds from every other case beside it.

use std::sync::Arc;

use jojobot_adapters::search::{IndexedMemory, Refresh, Retrieval};
use jojobot_domain::memory::search::{Behind, Coverage, Hit, Search, SearchQuery};
use jojobot_domain::memory::testing::InMemoryMemory;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, kinds};

fn finds(hits: &[Hit], id: &EntityId) -> bool {
    hits.iter()
        .any(|hit| matches!(hit, Hit::Entity { entity, .. } if &entity.id == id))
}

/// **The fill is refused before it reads, and nothing is evicted.** The index holds
/// one thing and owes a fill. The process then loses its kinds: the boot's own fill
/// and the refresh that makes up the owed one are both refused with the fault named,
/// the coverage says the index is behind, and the thing is still found once the
/// kinds are back, through a retrieval that makes no refresh of its own.
#[tokio::test]
async fn a_fill_in_a_process_with_no_kinds_is_refused_and_evicts_nothing() {
    kinds::load_shipped();
    let indexed = Arc::new(
        IndexedMemory::new(Arc::new(InMemoryMemory::booted())).expect("the search index opens"),
    );
    let bart = EntityId::person("person:bart");
    indexed
        .add_entity(NewEntity::new(bart.clone(), "Bart", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides with it");
    indexed.rebuild().await.expect("the boot scan reads");
    assert_eq!(
        indexed.index().memory_coverage(),
        Coverage::Loaded,
        "the index is filled before the fault"
    );

    // The index owes a fill, so the refresh below reaches the fill.
    indexed.index().refresh_failed();
    kinds::load(Vec::<String>::new());

    let refused = indexed.rebuild().await;
    assert!(
        matches!(
            refused,
            Err(MemoryError::KindsNeverLoaded { attempted: None })
        ),
        "a fill with no kinds names the fault: {refused:?}"
    );
    Refresh::refresh(&*indexed).await;
    assert_eq!(
        indexed.index().memory_coverage(),
        Coverage::Partial(Behind::Stale),
        "the refused fill leaves the index owing its fill"
    );

    // **Nothing was evicted**: with the kinds back and no refresh to refill it, the
    // index still holds the thing.
    kinds::load_shipped();
    let bare = Retrieval::new(indexed.index(), Vec::new());
    let hits = bare
        .search(&SearchQuery::text("Bart"))
        .await
        .expect("search ok");
    assert!(
        finds(&hits, &bart),
        "the index still holds what it held: {hits:?}"
    );
}
