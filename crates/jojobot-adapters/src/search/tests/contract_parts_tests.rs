//! **The searchable contract against the fake, one test per part**, each part on
//! an index of its own, so a read costs what its own part holds and not what
//! every case wrote.

use std::sync::Arc;

use jojobot_domain::memory::testing::{InMemoryMemory, contract};

use crate::search::{IndexedMemory, Retrieval};

async fn fake_searchable_contract_part(part: usize) {
    let state = Arc::new(crate::fold::Folded::new(Arc::new(
        InMemoryMemory::seeded_for_the_contract(),
    )));
    let store =
        Arc::new(IndexedMemory::over_reads(state.reads(), state.writer()).expect("index opens"));
    // **The fold holds its image and no half refreshes before an answer**, so
    // each part reads what the writer's delivery left in the index. A fold with
    // no image, read through a refreshing half, finds every write by a scan and
    // stays green with the writer-to-index subscription removed.
    state.rebuild().await.expect("the fold loads");
    store.rebuild().await.expect("the boot scan reads");
    let ran = contract::run_part_searchable(
        &*state,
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
    the_contract_holds_over_the_fake_part_04 = 4,
    the_contract_holds_over_the_fake_part_11 = 11,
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
/// companion claim the caller sends. The log writes the generation itself, so the write handle
/// has no such verb; `an_archive_numbers_the_spec_it_leaves_in_the_act_over_the_log` holds the
/// act on `update_fact`.
#[tokio::test]
#[ignore = "the case sends a companion claim beside an archive; the write handle has no verb for it, the log numbers the spec itself"]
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

/// **Every case of the searchable contract, alone on a log world and its index.** A part stops
/// at its first failing memory case, so the retrieval cases of parts 04 and 11 never ran over
/// the log index. Each position runs by itself on a world of its own, but the two memory cases
/// that cannot hold over the log (positions 78 and 191 of the memory list, named in the log
/// partitions above), and every other case holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_searchable_case_holds_alone_over_the_log_but_two() {
    use crate::testing::{log_harness::LogHarness, log_memory::LogMemory};
    let total = contract::case_count();
    let names = contract::case_names();
    let skipped: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            name.starts_with("an_archive_and_its_generation_claim_land_as_one_act")
                || name.starts_with("a_store_refuses_a_text_edit_nothing_applied")
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        skipped.len(),
        2,
        "the two cases that cannot hold over the log"
    );
    let mut ran = 0usize;
    for i in (0..total).filter(|i| !skipped.contains(i)) {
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
        .unwrap_or_else(|_| panic!("position {i}: {} fails alone over the log", names[i]));
    }
    assert_eq!(
        ran,
        contract::searchable_case_count() - 2,
        "every searchable case but the two ran, once"
    );
}

/// **The searchable contract's parts cover every case once**, retrieval
/// included.
#[test]
fn the_parts_of_the_searchable_contract_cover_every_case() {
    contract::searchable_parts_cover_every_case(contract::PARTS);
}
