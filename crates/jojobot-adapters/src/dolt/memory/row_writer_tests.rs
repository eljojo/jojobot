//! Rewrites after job captures and merges over the log.
use std::sync::Arc;
use jiff::civil::date;
use jojobot_domain::memory::{Memory, EntityId, FactAddress, FactId, NewEntity, NewFact};
use crate::testing::log_harness::LogHarness;
use crate::testing::log_memory::LogMemory;
use crate::writer::Writer;

struct World {
    harness: Arc<LogHarness>,
    memory: Arc<LogMemory>,
    writer: Writer,
}
async fn world(_name: &str) -> World {
    let harness = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
    World { memory: Arc::new(LogMemory::of(&harness)), writer: harness.writer(), harness }
}
fn id(handle: &str) -> EntityId { EntityId(handle.to_string()) }
impl World {
    async fn add(&self, handle: &str, name: &str) {
        self.memory.add_entity(NewEntity::new(id(handle), name, "fixture"))
            .await.expect("add").written().expect("not blocked");
    }
    async fn capture(&self, fact: NewFact, through_the_job: bool) -> jojobot_domain::memory::Fact {
        let memory = self.memory.clone();
        let work = self.writer.run(async move { memory.capture(fact).await });
        let captured = if through_the_job {
            let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator);
            jojobot_domain::log::claims::job::within(job, work).await
        } else { work.await };
        captured.expect("capture").written().expect("not blocked")
    }
}

#[tokio::test]
async fn a_rewrite_unstars_a_claim_the_job_route_starred() {
    let world = world("row-writer-unstar").await;
    world.add("bot:lisa", "Lisa").await;
    let mut addresses = Vec::new();
    for content in ["rule one", "rule two", "rule three"] {
        let mut rule = NewFact::about(id("bot:lisa"), content, date(2026, 4, 19));
        rule.fields = [("starred".to_string(), "true".to_string())].into();
        addresses.push(world.capture(rule, true).await.address());
    }
    let seats = |world: &World| {
        let seam = world.harness.clone();
        async move {
            seam.read_claims(|state| {
                state
                    .resolve("bot:lisa")
                    .map(|bot| state.starred_rules(bot).len())
            })
        }
    };
    assert_eq!(seats(&world).await, Some(3));
    let (memory, first) = (world.memory.clone(), addresses[0].clone());
    world
        .writer
        .run(async move {
            memory
                .update_fact(
                    &first,
                    jojobot_domain::memory::FactPatch {
                        fields: [("starred".to_string(), "false".to_string())].into(),
                        ..Default::default()
                    },
                    &id("bot:lisa"),
                )
                .await
                .expect("the claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    assert_eq!(
        seats(&world).await,
        Some(2),
        "the unstarred rule left its seat"
    );
}

#[tokio::test]
async fn a_rewrite_after_a_merge_revises_the_moved_claim_and_not_the_survivors() {
    let world = world("row-writer-merged-rewrite").await;
    world.add("person:homer", "Homer").await;
    world.add("person:bart", "Bart").await;
    let folded = world
        .capture(
            NewFact::about(
                id("person:bart"),
                "the folded thing's claim",
                date(2026, 4, 19),
            ),
            true,
        )
        .await;
    let own = world
        .capture(
            NewFact::about(
                id("person:homer"),
                "the survivor's own claim",
                date(2026, 4, 19),
            ),
            true,
        )
        .await;
    assert_eq!((folded.id.as_str(), own.id.as_str()), ("f1", "f1"));
    let (memory, from, to) = (world.memory.clone(), id("person:bart"), id("person:homer"));
    world
        .writer
        .run(async move {
            memory
                .merge(
                    &from,
                    &to,
                    Some("filed twice"),
                    date(2026, 4, 20),
                    &id("person:homer"),
                    None,
                )
                .await
                .expect("the merge runs");
        })
        .await;
    // Served now: the survivor's own claim is f1 and the moved one is f2.
    let (memory, caller) = (world.memory.clone(), id("person:marge"));
    world.add("person:marge", "Marge").await;
    let moved = FactAddress::new(id("person:homer"), FactId("f2".into()));
    world
        .writer
        .run(async move {
            memory
                .update_fact(
                    &moved,
                    jojobot_domain::memory::FactPatch {
                        content: Some("the moved claim, rewritten".to_string()),
                        ..Default::default()
                    },
                    &caller,
                )
                .await
                .expect("the moved claim is rewritten")
                .written()
                .expect("not blocked");
        })
        .await;
    let read = world
        .memory
        .recall(&id("person:homer"))
        .await
        .expect("the rows read");
    let by_content: Vec<&str> = read.iter().map(|held| held.content.as_str()).collect();
    assert!(
        by_content.contains(&"the survivor's own claim"),
        "the survivor's own claim is as it was: {by_content:?}"
    );
    let seam = world.harness.clone();
    let in_state: Vec<String> = seam.read_claims(|state| {
        ["person:homer#f1", "person:homer#f2"]
            .iter()
            .filter_map(|address| state.claim_at(address))
            .filter_map(|located| {
                state
                    .record(&located.record)
                    .map(|r| r.claim.content.clone())
            })
            .collect()
    });
    assert_eq!(
        in_state,
        ["the survivor's own claim", "the moved claim, rewritten"],
        "the State revised the moved claim and left the survivor's"
    );
}


