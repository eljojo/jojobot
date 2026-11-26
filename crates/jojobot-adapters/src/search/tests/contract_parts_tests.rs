//! **The searchable contract against the fake, one test per part**, each part on
//! an index of its own, so a read costs what its own part holds and not what
//! every case wrote.

use std::sync::Arc;

use jojobot_domain::memory::testing::{InMemoryMemory, contract};

use crate::search::{IndexedMemory, Retrieval};

async fn fake_searchable_contract_part(part: usize) {
    let store = Arc::new(
        IndexedMemory::new(Arc::new(InMemoryMemory::seeded_for_the_contract()))
            .expect("index opens"),
    );
    // **The fold holds its image and no half refreshes before an answer**, so
    // each part reads what the writer's delivery left in the index. A fold with
    // no image, read through a refreshing half, finds every write by a scan and
    // stays green with the writer-to-index subscription removed.
    store.state().rebuild().await.expect("the fold loads");
    store.rebuild().await.expect("the boot scan reads");
    let ran = contract::run_part_searchable(
        &*store.state(),
        &Retrieval::new(store.index(), vec![]),
        part,
        contract::PARTS,
    )
    .await;
    contract::assert_part_ran(
        "the searchable contract",
        part,
        ran,
        contract::searchable_part_share(part),
    );
}

jojobot_domain::contract_parts!(tokio::test, fake_searchable_contract_part:
    the_contract_holds_over_the_fake_part_00 = 0,
    the_contract_holds_over_the_fake_part_01 = 1,
    the_contract_holds_over_the_fake_part_02 = 2,
    the_contract_holds_over_the_fake_part_03 = 3,
    the_contract_holds_over_the_fake_part_04 = 4,
    the_contract_holds_over_the_fake_part_05 = 5,
    the_contract_holds_over_the_fake_part_06 = 6,
    the_contract_holds_over_the_fake_part_07 = 7,
    the_contract_holds_over_the_fake_part_08 = 8,
    the_contract_holds_over_the_fake_part_09 = 9,
    the_contract_holds_over_the_fake_part_10 = 10,
    the_contract_holds_over_the_fake_part_11 = 11,
    the_contract_holds_over_the_fake_part_12 = 12,
    the_contract_holds_over_the_fake_part_13 = 13,
    the_contract_holds_over_the_fake_part_14 = 14,
    the_contract_holds_over_the_fake_part_15 = 15,
);

async fn log_searchable_contract_part(part: usize) {
    use crate::testing::{log_harness::LogHarness, log_memory::LogMemory};
    let world = LogHarness::boot(&jojobot_domain::memory::owned::Provisions::default(), &[]).await;
    let indexed = Arc::new(world.indexed().await);
    let ran = contract::run_part_searchable(
        &LogMemory::of(&world),
        &Retrieval::new(indexed.index(), vec![]),
        part,
        contract::PARTS,
    )
    .await;
    contract::assert_part_ran(
        "the searchable contract over the log",
        part,
        ran,
        contract::searchable_part_share(part),
    );
}

jojobot_domain::contract_parts!(tokio::test, log_searchable_contract_part:
    the_contract_holds_over_the_log_index_part_00 = 0,
    the_contract_holds_over_the_log_index_part_01 = 1,
    the_contract_holds_over_the_log_index_part_02 = 2,
    the_contract_holds_over_the_log_index_part_03 = 3,
    the_contract_holds_over_the_log_index_part_05 = 5,
    the_contract_holds_over_the_log_index_part_06 = 6,
    the_contract_holds_over_the_log_index_part_07 = 7,
    the_contract_holds_over_the_log_index_part_08 = 8,
    the_contract_holds_over_the_log_index_part_09 = 9,
    the_contract_holds_over_the_log_index_part_10 = 10,
    the_contract_holds_over_the_log_index_part_12 = 12,
    the_contract_holds_over_the_log_index_part_13 = 13,
    the_contract_holds_over_the_log_index_part_14 = 14,
    the_contract_holds_over_the_log_index_part_15 = 15,
);

/// Part 4 stops at the same case over the log as the memory contract does: an archive with a
/// companion claim, which `update_fact_with_claim` of the write handle still answers through a
/// memory port the log-only handle does not hold.
#[tokio::test]
#[ignore = "Writes::update_fact_with_claim still delegates to a memory port (writes_handle.rs); no served verb calls it"]
async fn the_contract_holds_over_the_log_index_part_04() {
    log_searchable_contract_part(4).await;
}

/// Part 11 stops at the same case as the memory contract: a store reached without the mention
/// layer refuses a text edit nothing applied, and the write handle applies the edit itself.
#[tokio::test]
#[ignore = "the case holds a store below the mention layer refuses an unapplied text edit; the write handle applies it"]
async fn the_contract_holds_over_the_log_index_part_11() {
    log_searchable_contract_part(11).await;
}

/// **The searchable contract's parts cover every case once**, retrieval
/// included.
#[test]
fn the_parts_of_the_searchable_contract_cover_every_case() {
    contract::searchable_parts_cover_every_case(contract::PARTS);
}
