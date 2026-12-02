//! Read admission uses the declarations of this log.
use crate::testing::log_harness::LogHarness;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::Origin;
use jojobot_domain::memory::{EntityId, MemoryError};

#[tokio::test]
async fn a_fold_reads_a_kind_its_store_declares_and_refuses_one_it_does_not() {
    let harness = LogHarness::boot(&Provisions::default(), &[]).await;
    let declarations = harness.read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(
            state,
            "sloth",
            Some(Origin::Declared),
        )
    });
    assert!(!declarations.is_empty(), "the fixture declares a new kind");
    harness.submit_events(declarations).await;
    let admitted = harness
        .reads
        .referring_to(&EntityId("sloth:slow".to_string()))
        .await;
    assert!(
        admitted.is_ok(),
        "the fold refused a kind its store declares: {admitted:?}"
    );
    let refused = harness
        .reads
        .referring_to(&EntityId("walrus:tusky".to_string()))
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named")),
        "the fold admitted a kind its store does not declare: {refused:?}"
    );
}
