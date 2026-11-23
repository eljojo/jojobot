//! **The seeded command sequences of `fold_agreement`, over the real store.**
//!
//! Each seed gets a database of its own. After the sequence the fold the writes
//! patched is compared, read by read and in order, with a fold whose claims State
//! is replayed from the event log those writes left, as a boot builds it. The
//! claim rows are not asked: a write no longer keeps them. A failure names the
//! seed; the same seed replays it over the fake in `fold_agreement_fake`.

use std::sync::Arc;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::fold_agreement::{check_seed_replayed, landed_enough};
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};

/// The seeds a default run over the real store draws, and the steps each takes.
/// Fewer than over the fake: each step is a statement or more.
const SEEDS: std::ops::Range<u64> = 0..12;
const STEPS: usize = 30;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fold_the_writes_patched_serves_what_a_fold_replayed_from_the_log_serves() {
    let scratch = Scratch::new("agreement");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let mut failures = Vec::new();
    let mut traces = Vec::new();
    for seed in SEEDS {
        let pool = migrated_database(&server, &format!("agree{seed}"))
            .await
            .expect("a database of its own");
        migrate::run(&pool).await.expect("the schema");
        jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
            .await
            .expect("the kinds are seeded");
        // Entity writes are decided over the claims State a writer holds, so the
        // store is journaled and its claims are imported before the fold writes.
        let store = jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .store;
        let replay_pool = pool.clone();
        let replay = || async move {
            // A fold of its own, over a store of its own, whose State is built by
            // replaying the ledgers the first writer left.
            let replayed = Folded::new(Arc::new(DoltMemory::open(replay_pool.clone()).journaled()));
            replayed
                .writer()
                .open_ledgers(&replay_pool)
                .await
                .expect("the ledgers open over the log");
            replayed.rebuild().await.expect("the replayed fold fills");
            replayed
        };
        match check_seed_replayed(seed, STEPS, store, replay).await {
            Ok(trace) => traces.push(trace),
            Err(report) => failures.push(report),
        }
    }
    server.stop().await;
    assert!(
        failures.is_empty(),
        "{} of {} seeds disagree; replay one with its seed.\n{}",
        failures.len(),
        SEEDS.end - SEEDS.start,
        failures.join("\n\n")
    );
    // Agreement over writes that did not land agrees about nothing.
    if let Err(why) = landed_enough(&traces) {
        panic!("the writes did not land through the fold: {why}");
    }
}
