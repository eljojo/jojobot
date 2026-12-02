//! Rewrites after job captures and merges over the log.
use crate::testing::log_harness::LogHarness;
use crate::writer::Writer;
use jiff::civil::date;
use jojobot_domain::memory::{EntityId, FactAddress, FactId, NewEntity, NewFact};
use std::sync::Arc;

struct World {
    harness: Arc<LogHarness>,
    writer: Writer,
}
async fn world(_name: &str) -> World {
    let harness = Arc::new(LogHarness::boot(&Default::default(), &[]).await);
    World {
        writer: harness.writer(),
        harness,
    }
}
fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

#[tokio::test]
async fn a_job_capture_after_a_merge_keeps_the_rows_and_replay_in_agreement() {
    use jojobot_domain::log::claims::{ClaimEvent, KeyId, State};

    let world = world("row-writer-merged-ordinal").await;
    for (handle, name) in [
        ("person:bart", "Bart"),
        ("person:homer", "Homer"),
        ("person:marge", "Marge"),
    ] {
        world.add(handle, name).await;
    }
    let fact = |handle: &str, value: &str| {
        let mut fact = NewFact::about(id(handle), "a key write", date(2026, 4, 19));
        fact.fields = [("k".to_string(), value.to_string())].into();
        fact.sets = ["k".to_string()].into();
        fact
    };
    for value in ["a1", "a2", "a3"] {
        world.capture(fact("person:bart", value), true).await;
    }
    world.capture(fact("person:homer", "b1"), true).await;
    let merge = |from: &str, to: &str| {
        let (memory, from, to) = (world.harness.writes.clone(), id(from), id(to));
        world.writer.run(async move {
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
    };
    merge("person:bart", "person:homer").await;
    let seam = world.harness.clone();
    assert_eq!(
        seam.read_claims(|state| state.next_ordinal(
            state.resolve("person:homer").expect("the survivor"),
            &KeyId("k".into()),
        )),
        5,
        "the folded three writes precede the survivor's next write"
    );
    let written = world.capture(fact("person:homer", "after"), true).await;
    let record = seam.read_claims(|state| {
        state
            .claim_at(&written.address().to_string())
            .expect("the captured claim is held")
            .record
            .clone()
    });
    let ordinal = claim_events(&world)
        .await
        .into_iter()
        .find_map(|event| match event.payload {
            ClaimEvent::FieldWritten {
                record: held,
                key,
                ordinal,
                ..
            } if held == record && key.0 == "k" => Some(ordinal),
            _ => None,
        })
        .expect("the job appended its key write");
    assert_eq!(ordinal, 5, "the job stores the merged stream's place");

    let values = |history: Vec<jojobot_domain::memory::FieldWrite>| {
        history
            .into_iter()
            .map(|write| write.value)
            .collect::<Vec<_>>()
    };
    let state_values = |state: &State, handle: &str| {
        values(
            state
                .key_trails(state.resolve(handle).expect("the survivor resolves"))
                .history
                .remove("k")
                .expect("the key has a history"),
        )
    };
    let before = values(
        world
            .harness
            .reads
            .history(&id("person:homer"), "k")
            .await
            .unwrap(),
    );
    assert_eq!(
        before,
        ["a1", "a2", "a3", "b1", "after"].map(|v| Some(v.into()))
    );
    assert_eq!(
        seam.read_claims(|state| state_values(state, "person:homer")),
        before
    );

    world.capture(fact("person:marge", "c1"), true).await;
    merge("person:homer", "person:marge").await;
    let rows = values(
        world
            .harness
            .reads
            .history(&id("person:marge"), "k")
            .await
            .unwrap(),
    );
    assert_eq!(
        rows,
        ["a1", "a2", "a3", "b1", "after", "c1"].map(|v| Some(v.into()))
    );
    assert_eq!(
        seam.read_claims(|state| state_values(state, "person:marge")),
        rows
    );
    let events = claim_events(&world).await;
    let imported = State::replay(&events);
    assert_eq!(state_values(&imported, "person:marge"), rows);
}

async fn claim_events(
    world: &World,
) -> Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>> {
    use jojobot_domain::log::LogStore;
    world
        .harness
        .log()
        .read_from(jojobot_domain::log::Position(0), 1000)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().iter())
        .filter_map(|bytes| {
            crate::claims_log::codec::decode_own(bytes).expect("every claims event decodes")
        })
        .collect()
}

impl World {
    async fn add(&self, handle: &str, name: &str) {
        self.harness
            .writes
            .add_entity(NewEntity::new(id(handle), name, "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    async fn capture(&self, fact: NewFact, through_the_job: bool) -> jojobot_domain::memory::Fact {
        let memory = self.harness.writes.clone();
        let work = self.writer.run(async move { memory.capture(fact).await });
        let captured = if through_the_job {
            let job =
                jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator);
            jojobot_domain::log::claims::job::within(job, work).await
        } else {
            work.await
        };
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
    let (memory, first) = (world.harness.writes.clone(), addresses[0].clone());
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
    let (memory, from, to) = (
        world.harness.writes.clone(),
        id("person:bart"),
        id("person:homer"),
    );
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
    let (memory, caller) = (world.harness.writes.clone(), id("person:marge"));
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
        .harness
        .reads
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
