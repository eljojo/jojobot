//! A boot declares this build's shipped kinds before anything parses old text against them.
//! The preceding log holds the caller's kind and lacks the shipped kind objects;
//! the startup must fill those objects before it reads old text against the State.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::types::{Field, Origin, ValueType};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_declares_the_kinds_before_the_permanent_id_pass_reads_them() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-kinds-before-ids");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    // The log is begun, so the import is done, and it holds no kind object: the shape of a
    // log written before the State held kinds.
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_declaration_rows(
        seeding.pool(),
        "walrus",
        Origin::Declared,
        &[Field::new("tusks", ValueType::Number)],
    )
    .await
    .expect("the preceding declaration keys land");
    jojobot_adapters::testing::legacy::import_claims_now(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_kind_in_log(seeding.pool(), "walrus", Origin::Declared)
        .await
        .expect("the preceding release kind event");
    seeding.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");

    let declared = booted
        .reads
        .declared_kinds()
        .await
        .expect("the State's kinds read");
    assert!(
        declared.contains(&("walrus".to_string(), Origin::Declared)),
        "the caller's kind reached the State: {declared:?}"
    );
    assert!(
        declared.iter().any(|(token, _)| token == "work"),
        "the shipped kinds are declared: {declared:?}"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
