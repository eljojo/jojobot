//! **A claim a merged survivor cannot serve is named, and the address named reads
//! it, through the stack the binary builds.** The log holds the claim and
//! its history; this drives the real store under `open_provisioned` and
//! `assemble_memory`, where the image answers every read from memory and a layer
//! that left the default in place would say nothing is unserved.
//!
//! **A test binary of its own, because `open_provisioned` seeds a process-wide
//! kind set and refuses a second call.**

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, FactAddress, FactId, NewEntity, NewFact};

use jojobot_adapters::testing::Scratch;

#[tokio::test]
async fn the_stack_the_binary_builds_names_the_claim_a_survivor_cannot_serve_and_reads_it() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-unserved");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();
    let mut server = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");

    let supplied = jojobot_mcp::provisions();
    let fixture = jojobot_adapters::testing::TestStore::knowing(server.pool(), supplied).await;
    let homer = EntityId("person:homer".into());
    let apu = EntityId("person:apu".into());
    for (id, name, what) in [
        (&homer, "Homer", "keeps bees"),
        (&apu, "Apu", "runs the store"),
    ] {
        fixture
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        fixture
            .writes
            .capture(NewFact::about(id.clone(), what, date(2026, 9, 1)))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let mut stray = jojobot_adapters::testing::claims_events(server.pool())
        .await
        .into_iter()
        .find(|event| {
            matches!(&event.payload,
            jojobot_domain::log::claims::ClaimEvent::RecordCreated { claim, .. }
            if claim.content == "runs the store")
        })
        .unwrap();
    if let jojobot_domain::log::claims::ClaimEvent::RecordCreated { record, claim } =
        &mut stray.payload
    {
        record.0 = "stray-claim".into();
        claim.label = "f9".into();
        claim.content = "a stray claim".into();
    }
    fixture
        .writes
        .merge(
            &apu,
            &homer,
            Some("filed twice"),
            date(2026, 9, 2),
            &homer,
            None,
        )
        .await
        .unwrap();
    jojobot_adapters::testing::plant_claim_event(server.pool(), "stray-claim", &stray).await;
    drop(fixture);
    server.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands over the log");
    let reads = booted.reads.clone();

    let stray = FactAddress::new(apu.clone(), FactId("f9".into()));
    let named = reads
        .unmapped_claims(&homer)
        .await
        .expect("the reads answer");
    assert_eq!(
        named.iter().map(|claim| &claim.address).collect::<Vec<_>>(),
        vec![&stray],
        "the claim is named from the State"
    );
    assert!(
        reads
            .unmapped_claims(&apu)
            .await
            .expect("the reads answer")
            .is_empty(),
        "the folded thing names nothing of its own"
    );
    let history = reads
        .claim_history(&stray)
        .await
        .expect("the address named reads the claim");
    assert_eq!(history.len(), 1, "{history:?}");
    // The positive half: what the survivor serves is untouched.
    let served = reads.recall(&homer).await.expect("recall reads");
    assert!(
        served.iter().all(|fact| fact.content != "a stray claim"),
        "the stray claim is not served as a claim of the survivor: {served:?}"
    );
    assert!(
        served.iter().any(|fact| fact.content == "runs the store"),
        "the claim the event maps is served: {served:?}"
    );
    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
