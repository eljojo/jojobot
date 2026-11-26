//! **A write through the log path is found by search afterwards.** The production boot,
//! `wiring::boot_store`, makes the handle over the writer's log and the search index that
//! follows the writer. This boots it over a real store, writes a thing, a claim and an edit
//! of the claim through `Booted::writes`, and asks `Booted::search` for what each wrote.
//!
//! **A test binary of its own, because `boot_store` seeds a process-wide kind set and
//! refuses a second call.**

use std::sync::Arc;

use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::search::{Hit, SearchQuery};
use jojobot_domain::memory::{EntityId, FactPatch, NewEntity, NewFact};

/// The handles of the things a text search finds.
async fn found(
    search: &Arc<dyn jojobot_domain::memory::search::Search>,
    text: &str,
) -> Vec<String> {
    search
        .search(&SearchQuery::text(text))
        .await
        .expect("search answers")
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        })
        .collect()
}

/// The words of the claims a text search finds.
async fn claims_found(
    search: &Arc<dyn jojobot_domain::memory::search::Search>,
    text: &str,
) -> Vec<String> {
    search
        .search(&SearchQuery::text(text))
        .await
        .expect("search answers")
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
    let (writes, search) = (booted.writes.clone(), booted.search.clone());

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
        found(&search, "Sigma")
            .await
            .contains(&"thing:sigma".to_string()),
        "search finds what the handle over the log wrote"
    );

    // **A claim captured through the handle, and the same claim edited through it, are
    // found by what they say now**: the index reads the thing again after each, so the old
    // words stop answering and the new ones start.
    let sigma = EntityId("thing:sigma".into());
    let claim = writes
        .capture(NewFact::about(
            sigma.clone(),
            "Sigma keeps marmalade",
            jiff::civil::date(2026, 11, 25),
        ))
        .await
        .expect("the claim is captured")
        .written()
        .expect("nothing blocks it");
    assert!(
        claims_found(&search, "marmalade")
            .await
            .contains(&"Sigma keeps marmalade".to_string()),
        "search finds the claim the handle captured"
    );
    writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("Sigma keeps quince".into()),
                ..Default::default()
            },
            &EntityId("bot:gamma".into()),
        )
        .await
        .expect("the claim is edited")
        .written()
        .expect("nothing blocks it");
    assert!(
        claims_found(&search, "quince")
            .await
            .contains(&"Sigma keeps quince".to_string()),
        "search finds the claim as the handle edited it"
    );
    assert!(
        !claims_found(&search, "marmalade")
            .await
            .contains(&"Sigma keeps marmalade".to_string()),
        "the words the edit replaced no longer answer"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
