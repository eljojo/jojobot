//! **Every pass after the store answers is best-effort, except the read that
//! decides whether the claims log begins.**
//!
//! `wiring::boot_store` runs several passes over the store after it comes up
//! — the fold and search rebuilds, the mention migration, the identity seed.
//! None of them refuses the boot on failure: each is a cache, an index or a
//! repair over a store that is already the truth, and refusing to start over
//! one of them would be a worse outcome than serving on what the store already
//! has.
//!
//! **The decision to begin a fresh log stops the boot when it cannot be made.**
//! A log that holds no claims event begins fresh only over a store that holds
//! no memory rows, and `memory_rows_held` reads the `entity` and `fact` tables
//! to say so. A boot that could not read them and began a fresh log anyway would
//! serve a State with no history over rows that exist, and the first emission
//! would make the log look begun for good. A transient failure heals on the
//! restart, because nothing was appended. The case drops `fact` after the
//! schema migration that creates it has been recorded: the server comes up and
//! the read cannot find that table, so the boot stops and says why.
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set
//! on success, and a case running beside this one would see it already
//! loaded.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::free_port;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::kinds;

use jojobot_adapters::testing::Scratch;

#[tokio::test]
async fn boot_store_stops_when_the_claims_import_cannot_read_a_healthy_store() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-survives-read-failure");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    // Bring the store up once, apply the schema, then break one table the
    // schema ledger will not know to repair on the next start. The read that
    // decides whether the log begins fresh reads it.
    let mut server = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(server.pool())
        .await
        .expect("the schema applies");
    sqlx::raw_sql("DROP TABLE fact")
        .execute(server.pool())
        .await
        .expect("the table this case means to remove is droppable");
    server.stop().await;

    // A fresh boot against the same data directory — the shape of a real
    // restart. The schema ledger records the migration that created
    // `fact` as already applied, so this run's own `migrate::run` will not
    // recreate it: the read of the memory rows will hit a real "table doesn't
    // exist" error.
    let refused = match jojobot::wiring::boot_store(&path, port, Clock::Real).await {
        Ok(booted) => {
            let mut store = booted.store;
            store.stop().await;
            panic!("an unreadable store must stop the boot, and the boot stood");
        }
        Err(refused) => refused,
    };
    assert!(
        refused.to_string().contains("claims import"),
        "the boot says why it stopped: {refused}"
    );
    drop(scratch);
    kinds::load_shipped();
}
