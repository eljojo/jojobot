//! Contract: scoped names are served from the claims State a write landed in, to the handles
//! asked for and to no others.

use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::mention::Named;
use jojobot_domain::memory::{EntityId, NewEntity};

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

    let holds = |handle: &str| {
        harness
            .reads
            .at(|state| state.holds(&EntityId(handle.into())))
            .expect("the State answers")
    };
    assert!(
        holds("thing:alpha"),
        "the name of the thing a write landed is served"
    );
    assert!(!holds("thing:omega"), "a handle nothing wears is not held");
}
