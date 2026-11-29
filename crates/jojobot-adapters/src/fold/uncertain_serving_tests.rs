//! Exact old-snapshot answers while the served rail is uncertain.
use crate::served_state::{LeaseSource, ServedState};
use crate::testing::log_harness::LogHarness;
use jojobot_domain::log::claims::{ClaimsLender, State};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, NewFact};
use std::sync::Arc;

struct Held(State);
impl ClaimsLender for Held {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        read(&self.0);
        true
    }
}
struct NoLeases;
#[async_trait::async_trait]
impl LeaseSource for NoLeases {
    async fn renewals(&self) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        Ok(Vec::new())
    }
}

async fn uncertain(with_claim: bool) -> (ServedState, EntityId) {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    let boot = harness
        .log()
        .read_from(Position(0), 1000)
        .await
        .expect("the boot log");
    let cursor = boot.last().expect("the boot batch").range().last;
    let thing = EntityId::person("person:alpha");
    harness
        .writes
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("added")
        .written()
        .expect("not blocked");
    if with_claim {
        harness
            .writes
            .capture(NewFact {
                fields: [("agent".into(), "alpha".into())].into(),
                sets: ["agent".into()].into(),
                ..NewFact::about(
                    thing.clone(),
                    "before the unknown commit",
                    jiff::civil::date(2026, 9, 1),
                )
            })
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
    }
    // Replay the actual entity/claim events, leaving boot declarations out of the
    // one-object fixture whose complete scan cardinality is under test.
    let batches = harness
        .log()
        .read_from(cursor, 1000)
        .await
        .expect("the fixture log");
    let events: Vec<_> = batches
        .iter()
        .flat_map(|batch| batch.members().iter())
        .filter_map(|bytes| crate::claims_log::codec::decode_own(bytes).expect("the claims decode"))
        .collect();
    let held = State::replay(&events);
    assert_eq!(
        held.listing().len(),
        1,
        "the observed fixture holds exactly one object"
    );
    let served =
        ServedState::over_lender(harness.writer(), Arc::new(Held(held)), Arc::new(NoLeases));
    served.rebuild().await.expect("the image is filled");
    served.writer().mark_uncertain("memory");
    (served, thing)
}

#[tokio::test]
async fn a_read_while_the_rail_is_uncertain_is_served_from_the_state_and_asks_the_store_nothing() {
    let (served, thing) = uncertain(true).await;
    let facts = served
        .reads()
        .recall(&thing)
        .await
        .expect("served from the State");
    assert_eq!(
        facts.len(),
        1,
        "the document from before the unknown commit"
    );
}

#[tokio::test]
async fn a_scan_listing_no_declined_thing_is_served_from_the_state_while_the_rail_is_uncertain() {
    let (served, _) = uncertain(false).await;
    let docs = served.reads().scan().await.expect("served from the State");
    assert_eq!(docs.len(), 1, "the one thing the fold lists");
}

#[tokio::test]
async fn a_holder_query_with_nothing_declined_is_served_from_the_state_while_the_rail_is_uncertain()
{
    let (served, _) = uncertain(true).await;
    let held = served
        .reads()
        .keys_holding(
            "agent",
            &jojobot_domain::memory::filter::Test::NotEquals(String::new()),
            None,
        )
        .await
        .expect("served from the State");
    assert_eq!(held, vec![EntityId("person:alpha".into())]);
}
