//! **A store that holds memory rows and no claims import in its log does not boot.**
//! Production imported its memory at 9.3.3 and a fresh store holds no rows, so a store
//! in this shape is one no build of this line has served. The boot names the store, the
//! rows and the way out instead of serving a State with no history.
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, Memory, NewEntity, NewFact};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_over_memory_rows_with_no_claims_import_stops_and_names_the_rows() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-rows-no-import");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    // An old-shape store: a thing and a claim in the memory tables, no claims event.
    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    let memory = DoltMemory::open(seeding.pool().clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    let homer = EntityId("person:homer".to_string());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        seeding.pool(),
        NewEntity::new(homer.clone(), "Homer", "fixture"),
    )
    .await
    .expect("the legacy entity row is seeded");
    memory
        .capture(NewFact::about(homer, "likes donuts", date(2026, 9, 2)))
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    seeding.stop().await;
    drop(memory);

    let refused = match jojobot::wiring::boot_store(&path, port, Clock::Real).await {
        Ok(_) => panic!("a boot over memory rows with no claims import must stop"),
        Err(refused) => refused.to_string(),
    };
    assert!(
        refused.contains("MEMORY ROWS AND NO CLAIMS IMPORT"),
        "the error names the shape of the store: {refused}"
    );
    assert!(
        refused.contains("restore a store a 9.3.3 or later build served"),
        "the error names the way out: {refused}"
    );

    drop(scratch);
    jojobot_domain::memory::kinds::load_shipped();
}
