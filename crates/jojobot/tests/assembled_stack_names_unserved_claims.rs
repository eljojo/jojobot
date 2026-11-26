//! **A claim a merged survivor cannot serve is named, and the address named reads
//! it, through the stack the binary builds.** The bare store names the claim and
//! reads it; this drives the real store under `open_provisioned` and
//! `assemble_memory`, where the image answers every read from memory and a layer
//! that left the default in place would say nothing is unserved.
//!
//! **A test binary of its own, because `open_provisioned` seeds a process-wide
//! kind set and refuses a second call.**

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, FactAddress, FactId, NewEntity, NewFact};

use jojobot_adapters::testing::Scratch;

async fn created(pool: &sqlx::MySqlPool, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.into());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        pool,
        NewEntity::new(id.clone(), name, "assembled-stack-case"),
    )
    .await
    .expect("the legacy entity row is seeded");
    id
}

#[tokio::test]
async fn the_stack_the_binary_builds_names_the_claim_a_survivor_cannot_serve_and_reads_it() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-unserved");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();
    let mut server = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");

    let supplied = jojobot_mcp::provisions();
    let bare = DoltMemory::open(server.pool().clone()).knowing(supplied.clone());

    let homer = created(server.pool(), "person:homer", "Homer").await;
    let apu = created(server.pool(), "person:apu", "Apu").await;
    for (who, what) in [(&homer, "keeps bees"), (&apu, "runs the store")] {
        bare.seed_capture(NewFact::about(who.clone(), what, date(2026, 9, 1)))
            .await
            .expect("capture ok")
            .written()
            .expect("nothing collides");
    }
    bare.seed_merge(
        &apu,
        &homer,
        Some("filed twice"),
        date(2026, 9, 2),
        &EntityId("bot:assistant".into()),
        None,
    )
    .await
    .expect("the fold lands");

    // A claim stored under the folded key that the merge event does not list,
    // present before the image is read: the store's own rows, as a restart finds
    // them.
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = ?")
        .bind(apu.as_str())
        .fetch_one(server.pool())
        .await
        .expect("the folded thing has a badge");
    for statement in [
        "INSERT INTO fact (entity, id, content, provenance, status, recorded_at)
         VALUES (?, 'f9', 'a stray claim', 'inference', 'active', '2026-09-03')",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, recorded_at)
         VALUES (?, 'f9', 1, 'a stray claim', 'inference', 'active', '2026-09-03')",
    ] {
        sqlx::query(statement)
            .bind(&badge)
            .execute(server.pool())
            .await
            .expect("the stray claim lands");
    }
    // **The store is the one a previous process left**: the legacy rows are imported into
    // the log, then the seeding server stops and the production boot opens the same store.
    jojobot_adapters::testing::legacy::import_claims_supplying(server.pool(), &supplied).await;
    server.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands over the imported store");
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
