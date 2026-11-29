//! A boot declares shipped kinds with the retired kind table absent.

use jojobot_adapters::dolt::{Dolt, migrate};
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_declares_the_shipped_kinds_without_the_retired_kind_table() {
    let scratch = Scratch::new("jojobot-boot-without-kind-table");
    let port = free_port();
    let mut seeding = Dolt::start(&scratch.0, port).await.expect("the store");
    migrate::run(seeding.pool()).await.expect("the schema");
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    seeding.stop().await;
    let booted = jojobot::wiring::boot_store(&scratch.0, port, Clock::Real)
        .await
        .expect("the boot stands without the retired table");
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = 'kind'",
    ).fetch_one(booted.store.pool()).await.expect("the schema reads");
    assert_eq!(tables, 0);
    let kinds = booted
        .reads
        .declared_kinds()
        .await
        .expect("the State's kinds");
    assert!(kinds.iter().any(|(token, _)| token == "work"));
    let mut store = booted.store;
    store.stop().await;
}
