//! **What the write and read handles promise over the writer and its log**, a
//! case for each promise, on an in-memory log.

mod declare_type_tests;
mod declared_read_tests;
mod entity_receipt_tests;
mod graph_walk_tests;
mod kind_set_tests;
mod kind_set_verbs_tests;
mod mention_contract_tests;
mod mention_step_tests;
mod refused_composite_tests;
mod second_claim_tests;
mod write_result_links_tests;

use jojobot_domain::log::claims::{entity_write, import};
use jojobot_domain::log::projection::Keeper;
use jojobot_domain::log::{LogStore, ObjectId, Position, RequestId};
use jojobot_domain::memory::{EntityId, NewEntity};

use crate::testing::log_harness::LogHarness;

/// A moment `second` seconds into the fixtures' timeline.
fn at(second: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_700_000_000 + second).expect("a fixed moment")
}

/// Commit a thing that wears `badge`, under no guard: setup.
async fn create(harness: &LogHarness, handle: &str, badge: &str) {
    let new = NewEntity::new(EntityId(handle.into()), handle, "fixture");
    let (events, _) = harness
        .read_claims(|state| entity_write::prepare_add_entity(state, &new, &ObjectId(badge.into())))
        .expect("the entity is admitted");
    let events = events.into_iter();
    harness
        .submit_events(
            events
                .map(|event| import::live(event, at(1), None))
                .collect(),
        )
        .await;
}

/// A log world holding `bot:homer` under `badge-b` and `person:homer` under `badge-1`.
async fn a_bot_and_homer() -> (LogHarness, EntityId) {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    create(&harness, "bot:homer", "badge-b").await;
    create(&harness, "person:homer", "badge-1").await;
    (harness, EntityId("person:homer".into()))
}

/// How many batches the log holds.
async fn batches(harness: &LogHarness) -> usize {
    let read = harness.log().read_from(Position(0), 10_000).await;
    read.expect("the log reads").len()
}

/// A call of `bot:homer` under the request id `id`.
fn a_call(id: &str) -> std::sync::Arc<jojobot_domain::request::Scope> {
    jojobot_domain::request::Scope::new(jojobot_domain::request::Request {
        bot: EntityId("bot:homer".into()),
        id: jojobot_domain::request::RequestId::parse(id).expect("a good id"),
        verb: "set_prose".into(),
        digest: "digest-alpha".into(),
    })
}

/// What the ledger holds for the id `alpha` of `bot:homer`.
fn landed_under_alpha(harness: &LogHarness) -> Option<String> {
    let memory = harness.writer().now();
    let commit = memory.ledger.lookup(
        &ObjectId("badge-b".into()),
        &RequestId("alpha".into()),
        jiff::Timestamp::now(),
    );
    commit.map(|commit| commit.landed.clone())
}
