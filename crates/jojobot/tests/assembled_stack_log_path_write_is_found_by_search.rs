//! **A write through the log path is found by search afterwards.** The production boot,
//! `wiring::boot_store`, makes the handles over the writer's log. This boots it over a real
//! store, writes a thing, a claim and an edit of the claim through `Booted::writes`, and asks
//! the search of `Booted::reads` for what each wrote.
//!
//! **A test binary of its own, because `boot_store` seeds a process-wide kind set and
//! refuses a second call.**

use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::search::{Hit, SearchQuery};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

/// The handles of the things a text search finds.
fn found(reads: &Reads, text: &str) -> Vec<String> {
    reads
        .search(&SearchQuery::text(text))
        .expect("search answers")
        .hits
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        })
        .collect()
}

/// The words of the claims a text search finds.
fn claims_found(reads: &Reads, text: &str) -> Vec<String> {
    reads
        .search(&SearchQuery::text(text))
        .expect("search answers")
        .hits
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Fact { fact, .. } => Some(fact.content.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_write_through_the_log_path_handle_is_found_by_search() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-log-path-search");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let booted = jojobot::wiring::boot_store(&path, free_port(), Clock::Real)
        .await
        .expect("the boot stands");
    let (writes, reads) = (booted.writes.clone(), booted.reads.clone());
    // The start read every word, and the server answers from that index: nothing is left for
    // the first search to read.
    assert_eq!(
        reads.read_words().expect("the words are read"),
        0,
        "the first search after a start reads no text again"
    );

    writes
        .add_entity(NewEntity::new(
            EntityId("thing:sigma".into()),
            "Sigma",
            "assembled-stack-case",
        ))
        .await
        .expect("the thing is created")
        .written()
        .expect("nothing collides");
    assert!(
        found(&reads, "Sigma").contains(&"thing:sigma".to_string()),
        "search finds what the handle over the log wrote"
    );

    // **A claim captured through the handle, and the same claim edited through it, are
    // found by what they say now**: after each the old words stop
    // answering and the new ones start.
    let sigma = EntityId("thing:sigma".into());
    let claim = writes
        .capture(build_new_fact(
            sigma.clone(),
            "Sigma keeps marmalade",
            jiff::civil::date(2026, 11, 25),
        ))
        .await
        .expect("the claim is captured")
        .written()
        .expect("nothing blocks it");
    assert!(
        claims_found(&reads, "marmalade").contains(&"Sigma keeps marmalade".to_string()),
        "search finds the claim the handle captured"
    );
    writes
        .update_fact(
            &claim.address(),
            build_fact_patch().with_content(Some("Sigma keeps quince".into())),
            &EntityId("bot:gamma".into()),
        )
        .await
        .expect("the claim is edited")
        .written()
        .expect("nothing blocks it");
    assert!(
        claims_found(&reads, "quince").contains(&"Sigma keeps quince".to_string()),
        "search finds the claim as the handle edited it"
    );
    assert!(
        !claims_found(&reads, "marmalade").contains(&"Sigma keeps marmalade".to_string()),
        "the words the edit replaced no longer answer"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
