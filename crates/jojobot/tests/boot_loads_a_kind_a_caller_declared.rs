//! **A boot over a store whose kind table holds a kind a caller declared reads a
//! handle of that kind.** The process parses a handle against its kind set, and
//! the build's list names only the shipped kinds. The kinds a caller declared
//! come from the claims State the boot's reconcile fills, so the set the boot
//! leaves holds them.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::types::{Field, Origin, ValueType};
use jojobot_domain::memory::{EntityId, Memory, kinds};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_loads_a_kind_a_caller_declared_so_its_handle_parses() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-caller-kind");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    let memory = DoltMemory::open(seeding.pool().clone());
    kinds::seed(&memory).await.expect("the kinds are seeded");
    memory
        .declare_kind(
            "walrus",
            Origin::Declared,
            vec![Field::new("tusks", ValueType::Number)],
        )
        .await
        .expect("the caller's kind lands in the table");
    seeding.stop().await;
    drop(memory);
    // A new process starts with no kinds loaded.
    kinds::load(Vec::<String>::new());

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");

    assert!(
        kinds::all().iter().any(|held| held == "walrus"),
        "the set the boot left holds the caller's kind: {:?}",
        kinds::all()
    );
    assert!(
        EntityId("walrus:morsel".into()).kind().is_some(),
        "a handle of the caller's kind parses"
    );
    assert!(
        kinds::all().iter().any(|held| held == "work"),
        "the shipped kinds stay in the set"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
    kinds::load_shipped();
}
