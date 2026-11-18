//! **A boot that imports the old rows stops when the storage check cannot read the
//! store.** The import marks the old
//! rows done and no later boot runs the check, so a boot that went on after an
//! unread check would leave those rows never checked.
//!
//! The store is the one an old build leaves, with a table the check reads put out of
//! reach. The boot must refuse with the check's own error and leave the import
//! undone, so the next boot is an importing boot again. (A process serves one store,
//! so the next boot is not run here.)
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_importing_boot_stops_on_an_unread_check_and_leaves_the_import_undone() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-unread-check");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    let memory = DoltMemory::open(seeding.pool().clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");
    // The first table the check reads. The import and the migrations do not.
    sqlx::query("RENAME TABLE merge_event TO merge_event_away")
        .execute(seeding.pool())
        .await
        .expect("the table is put out of reach");
    seeding.stop().await;
    drop(memory);

    let refused = match jojobot::wiring::boot_store(&path, port, Clock::Real).await {
        Ok(_) => panic!("an importing boot over an unreadable store must stop"),
        Err(refused) => refused.to_string(),
    };
    assert!(
        refused.contains("storage check could not read the store"),
        "the boot stops with the check's own error: {refused}"
    );

    let mut store = Dolt::start(&path, port).await.expect("the store comes up");
    let done = jojobot_adapters::claims_import::claims_import_done(
        &jojobot_adapters::writer::Writer::default(),
        store.pool(),
    )
    .await
    .expect("the log is read");
    assert!(!done, "the stopped boot left the import undone");
    store.stop().await;

    drop(scratch);
    jojobot_domain::memory::kinds::load_shipped();
}
