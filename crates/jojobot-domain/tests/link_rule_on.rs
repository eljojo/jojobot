//! Historical unmarked values remain text through renames and spelling reuse.

use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact, Override};

#[path = "support/claims_log.rs"]
mod claims_log;
#[path = "link_rule_on/legacy.rs"]
mod legacy;
#[path = "link_rule_on/rendering.rs"]
mod rendering;
#[path = "link_rule_on/write_results.rs"]
mod write_results;

async fn legacy_is_text(
    memory: &claims_log::World,
    holder: &EntityId,
    plain: &EntityId,
    marked: &EntityId,
    unlinked: &[&EntityId],
    expected_keys: &[&str],
) {
    let fields = memory.reads.fields(holder).await.unwrap();
    assert_eq!(fields["owner_of"], plain.to_string());
    assert_eq!(fields["legacy"], format!("kitchen, {plain}, {marked}"));
    let claims = memory.reads.recall(holder).await.unwrap();
    let links: Vec<_> = claims
        .iter()
        .flat_map(|fact| fact.field_handles())
        .collect();
    assert_eq!(links, vec![marked.clone(), marked.clone()]);
    let referring = memory.reads.referring_to(marked).await.unwrap();
    assert_eq!(referring.len(), 2);
    let declarations = memory.reads.declared_types().await.unwrap();
    let keys = jojobot_domain::memory::graph::reference_keys(&declarations);
    assert_eq!(
        keys, expected_keys,
        "the fixture declarations name these reference keys"
    );
    let held = jojobot_domain::memory::entitlement::ranked(
        &referring,
        marked,
        jiff::civil::date(2026, 8, 3),
        &keys,
        jojobot_domain::memory::entitlement::Widen::WhenEmpty,
    );
    assert_eq!(
        held.len(),
        if expected_keys.contains(&"legacy") {
            2
        } else {
            0
        },
        "held uses the marked link in the mixed value too"
    );
    for target in unlinked {
        assert!(
            memory.reads.referring_to(target).await.unwrap().is_empty(),
            "unmarked text links to neither the former nor the current owner: {target}"
        );
    }
    use jojobot_domain::memory::graph::{self, Along, Direction, Follow, GraphQuery};
    let mut paths = vec![Along::AnyEdge];
    for key in expected_keys {
        paths.push(Along::Relation((*key).into()));
    }
    for along in paths {
        let mut asks = vec![
            (holder, Direction::Out, vec![marked.clone()]),
            (marked, Direction::In, vec![holder.clone()]),
        ];
        asks.extend(unlinked.iter().map(|id| (*id, Direction::In, vec![])));
        for (root, direction, expected) in asks {
            let mut query = GraphQuery::subject(root.clone());
            query.include.facts = true;
            query.follow = Some(Follow {
                along: along.clone(),
                direction: Some(direction),
                ..Follow::hop()
            });
            let answer = graph::walk(&memory.reads, &[], &query).await.unwrap();
            assert_eq!(answer.objects.len(), 1);
            let reached: Vec<_> = answer.objects[0]
                .connected
                .iter()
                .map(|object| object.entity.id.clone())
                .collect();
            assert_eq!(
                reached, expected,
                "{root} {direction:?} along {along:?} follows marks only"
            );
        }
    }
}

#[tokio::test]
async fn link_rule_leftovers_unmarked_legacy_items_link_nowhere_after_rename_and_reuse() {
    let memory = claims_log::World::new().await;
    let [holder, alpha, beta, renamed] = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
        "work:contract-links-now",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [(&holder, "Holder"), (&alpha, "Alpha"), (&beta, "Beta")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    memory
        .writes
        .capture(contract::state(NewFact {
            fields: [("marked".into(), beta.to_string())].into_iter().collect(),
            ..NewFact::about(
                holder.clone(),
                "names a marked thing",
                jiff::civil::date(2026, 8, 1),
            )
        }))
        .await
        .unwrap()
        .written()
        .unwrap();
    let badge = memory
        .reads
        .list_entities(None)
        .await
        .unwrap()
        .into_iter()
        .find(|entity| entity.id == beta)
        .unwrap()
        .badge
        .unwrap();
    // This is historical stored text that the write guard cannot create now.
    legacy::fields(
        &memory,
        &holder,
        &[
            ("owner_of", alpha.as_str()),
            (
                "legacy",
                &format!(
                    "kitchen, {alpha}, {}",
                    jojobot_domain::memory::marked_stored_handle(&badge)
                ),
            ),
        ],
    )
    .await;
    legacy_is_text(&memory, &holder, &alpha, &beta, &[&alpha], &[]).await;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    for (fields, expected_keys) in [
        (
            vec![
                Field::listing("marked", ValueType::Reference),
                Field::listing("legacy", ValueType::Reference),
            ],
            vec!["legacy", "marked"],
        ),
        (
            vec![
                Field::new("marked", ValueType::Reference),
                Field::new("legacy", ValueType::Reference),
            ],
            vec!["legacy", "marked"],
        ),
        (vec![Field::new("legacy", ValueType::Text)], vec![]),
    ] {
        memory
            .writes
            .declare_type(DeclaredType::new("contract-legacy-links", fields), None)
            .await
            .unwrap();
        legacy_is_text(&memory, &holder, &alpha, &beta, &[&alpha], &expected_keys).await;
    }
    memory
        .writes
        .rename_entity(
            &alpha,
            &renamed,
            None,
            jiff::civil::date(2026, 8, 2),
            Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    legacy_is_text(&memory, &holder, &alpha, &beta, &[&renamed], &[]).await;
    memory
        .writes
        .add_entity(NewEntity::new(
            alpha.clone(),
            "Newcomer",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    legacy_is_text(&memory, &holder, &alpha, &beta, &[&alpha, &renamed], &[]).await;
}
