//! Contract: scoped names are served from the claims State a write landed in, to the handles
//! asked for and to no others.

use std::collections::BTreeSet;

use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::{EntityId, NewEntity, Wanted};

#[tokio::test]
async fn scoped_names_are_served_from_the_state_a_write_landed_in() {
    let harness = LogHarness::boot(&jojobot_mcp::provisions(), &[]).await;
    harness
        .writes
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "fixture",
        ))
        .await
        .expect("the entity lands")
        .written()
        .expect("the fixture name is distinct");

    let asking = |handle: &str| Wanted {
        handles: BTreeSet::from([EntityId(handle.into())]),
        ..Wanted::default()
    };
    let served = harness
        .reads
        .names(&asking("thing:alpha"))
        .await
        .expect("the State answers")
        .expect("the State says what the handle wears");
    assert!(
        served
            .known
            .iter()
            .any(|entity| entity.id == EntityId("thing:alpha".into())),
        "the name of the thing a write landed is served"
    );

    assert!(
        served.missed.is_empty(),
        "a handle a write landed is not missed: {:?}",
        served.missed
    );

    let scoped = harness
        .reads
        .names(&asking("thing:omega"))
        .await
        .expect("the State answers")
        .expect("the State says what the handle wears");
    assert_eq!(
        scoped.missed,
        vec![EntityId("thing:omega".into())],
        "a handle nothing wears is named as missed"
    );
}
