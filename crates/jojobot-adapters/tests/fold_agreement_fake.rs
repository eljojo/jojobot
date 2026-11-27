//! Links and historical values survive loading another State from the same log.

use jojobot_adapters::testing::{log_harness::LogHarness, log_memory::LogMemory};
use jojobot_domain::memory::{EntityId, owned::Provisions, testing::contract};

#[tokio::test]
async fn link_rule_leftovers_declarations_keep_the_same_links_through_the_fold() {
    // Sabotage: omit imported/replayed field-link events from State; the
    // four-address equality after replay must fail.
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let folded = LogHarness::boot(&Provisions::default(), &shipped).await;
    contract::a_declaration_replacement_and_key_removal_change_no_link(&LogMemory::of(&folded))
        .await;
    let targets = [
        EntityId("event:contract-listed-first".into()),
        EntityId("thing:contract-moved-second".into()),
    ];
    let mut before = Vec::new();
    for target in &targets {
        let facts = folded.reads.referring_to(target).await.unwrap();
        assert_eq!(facts.len(), 4, "two holders in each declaration order");
        before.push(
            facts
                .into_iter()
                .map(|fact| (fact.address().to_string(), fact.fields, fact.field_links))
                .collect::<Vec<_>>(),
        );
    }
    let log = folded.log().clone();
    drop(folded);
    let folded = LogHarness::boot_over(log, &Provisions::default(), &shipped).await;
    for (target, expected) in targets.iter().zip(before) {
        let after: Vec<_> = folded
            .reads
            .referring_to(target)
            .await
            .unwrap()
            .into_iter()
            .map(|fact| (fact.address().to_string(), fact.fields, fact.field_links))
            .collect();
        assert_eq!(after, expected, "a fill preserves values, links and order");
    }
}

#[tokio::test]
async fn link_rule_leftovers_mixed_history_survives_a_fold_reload() {
    // Sabotage: retain only the newest field write during replay; the
    // two-write history and post-replay history equality must fail.
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let folded = LogHarness::boot(&Provisions::default(), &shipped).await;
    contract::mixed_rename_reuse_and_merge_preserve_the_history(&LogMemory::of(&folded)).await;
    let holder = EntityId("person:contract-listed-bystander".into());
    let survivor = EntityId("work:theta".into());
    let fields = folded.reads.fields(&holder).await.unwrap();
    let links = folded.reads.referring_to(&survivor).await.unwrap();
    assert_eq!(links.len(), 1);
    let history = folded
        .reads
        .history(&holder, "contract_link_history")
        .await
        .unwrap();
    assert_eq!(history.len(), 2);
    let log = folded.log().clone();
    drop(folded);
    let folded = LogHarness::boot_over(log, &Provisions::default(), &shipped).await;
    assert_eq!(folded.reads.fields(&holder).await.unwrap(), fields);
    assert_eq!(folded.reads.referring_to(&survivor).await.unwrap(), links);
    assert_eq!(
        folded
            .reads
            .history(&holder, "contract_link_history")
            .await
            .unwrap(),
        history
    );
}
