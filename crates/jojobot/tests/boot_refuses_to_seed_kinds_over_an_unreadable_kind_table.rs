//! **A boot over a log that holds no kind, whose kind table cannot be read, stops.** The
//! table is where the kinds a caller declared are taken from, once, while the State holds
//! none. Declaring the shipped kinds over a table nobody read would leave a caller's kind
//! out for good, because a later boot finds kind objects and reads the table no more.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_does_not_seed_the_shipped_kinds_over_a_kind_table_it_could_not_read() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-unread-kind-table");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    // The table the boot reads is gone, so its read fails and does not answer empty.
    sqlx::query("DROP TABLE kind")
        .execute(seeding.pool())
        .await
        .expect("the kind table is dropped");
    seeding.stop().await;

    let refused = match jojobot::wiring::boot_store(&path, port, Clock::Real).await {
        Ok(_) => panic!("the boot stood over a kind table it could not read"),
        Err(why) => why.to_string(),
    };
    assert!(
        refused.contains("kind table could not be read"),
        "the boot named the unread kind table: {refused}"
    );
    drop(scratch);
}
