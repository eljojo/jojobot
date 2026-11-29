//! Reads decode kinds the process knows, including kinds held by another State.
use crate::testing::log_harness::LogHarness;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::Origin;
use jojobot_domain::memory::{EntityId, MemoryError};

#[tokio::test]
async fn a_read_decodes_known_kinds_and_refuses_an_unknown_token() {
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
    let other = LogHarness::boot(&Provisions::default(), &[]).await;
    let other_kind = other.read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(
            state,
            "walrus",
            Some(Origin::Declared),
        )
    });
    other.submit_events(other_kind).await;
    let decoded = harness
        .reads
        .referring_to(&EntityId("walrus:tusky".to_string()))
        .await;
    assert!(decoded.is_ok(), "a known kind still decodes: {decoded:?}");
    let refused = harness
        .reads
        .referring_to(&EntityId("unknown-read-kind:alpha".to_string()))
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named")),
        "the read decoded a kind no State declared: {refused:?}"
    );
}
