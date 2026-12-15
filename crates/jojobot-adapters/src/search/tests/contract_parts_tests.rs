//! **The searchable contract over a log world, one test per part**, each part on
//! an index of its own, so a read costs what its own part holds and not what
//! every case wrote.

use std::sync::Arc;

use jojobot_domain::memory::testing::contract;

use crate::search::Retrieval;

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

jojobot_domain::contract_parts!(complete tokio::test, log_searchable_contract_part:
    the_contract_holds_over_the_log_index_part_00 = 0,
    the_contract_holds_over_the_log_index_part_01 = 1,
    the_contract_holds_over_the_log_index_part_02 = 2,
    the_contract_holds_over_the_log_index_part_03 = 3,
    the_contract_holds_over_the_log_index_part_04 = 4,
    the_contract_holds_over_the_log_index_part_05 = 5,
    the_contract_holds_over_the_log_index_part_06 = 6,
    the_contract_holds_over_the_log_index_part_07 = 7,
    the_contract_holds_over_the_log_index_part_08 = 8,
    the_contract_holds_over_the_log_index_part_09 = 9,
    the_contract_holds_over_the_log_index_part_10 = 10,
    the_contract_holds_over_the_log_index_part_11 = 11,
    the_contract_holds_over_the_log_index_part_12 = 12,
    the_contract_holds_over_the_log_index_part_13 = 13,
    the_contract_holds_over_the_log_index_part_14 = 14,
    the_contract_holds_over_the_log_index_part_15 = 15,
);

/// Every retrieval case of the contract holds on an independent log and index.
///
/// A position with no retrieval case builds no index: the memory case there reads none, and
/// `every_case_of_the_contract_holds_alone_over_the_log` runs it alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_retrieval_case_holds_alone_over_the_log() {
    use crate::testing::{log_harness::LogHarness, log_memory::LogMemory};
    let total = contract::case_count();
    let retrieval = contract::searchable_case_count() - total;
    let (mut ran, mut worlds) = (0usize, 0usize);
    for i in 0..total {
        let (from, to) = contract::part_bounds(retrieval, i, total);
        if from == to {
            continue;
        }
        worlds += 1;
        ran += tokio::spawn(async move {
            let world =
                LogHarness::boot(&jojobot_domain::memory::owned::Provisions::default(), &[]).await;
            let indexed = Arc::new(world.indexed().await);
            contract::run_part_searchable(
                &LogMemory::of(&world),
                &Retrieval::new(indexed.index(), vec![]),
                i,
                total,
            )
            .await
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "position {i}: its memory case or retrieval case {from} fails alone over the log"
            )
        });
    }
    assert_eq!(worlds, retrieval, "each retrieval case has its own world");
    assert_eq!(
        ran,
        worlds + retrieval,
        "each world runs its retrieval case and the memory case at its position"
    );
}

/// **The searchable contract's parts cover every case once**, retrieval
/// included.
#[test]
fn the_parts_of_the_searchable_contract_cover_every_case() {
    contract::searchable_parts_cover_every_case(contract::PARTS);
}
