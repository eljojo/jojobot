use std::sync::Arc;

use super::*;
use jojobot_adapters::search::{IndexedMemory, Retrieval};
use jojobot_domain::memory::graph::{self, Along, Direction, Follow, GraphQuery};
use jojobot_domain::memory::search::{EdgeFilter, Hit, Search, SearchQuery};

#[tokio::test]
async fn link_rule_leftovers_search_and_walk_read_marked_own_and_held_fields() {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let [holder, plain, marked] = [
        "thing:contract-links-holder",
        "work:contract-links-alpha",
        "work:contract-links-beta",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [(&holder, "Holder"), (&plain, "Alpha"), (&marked, "Beta")] {
        world
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    world
        .writes
        .capture(NewFact {
            sets: ["labels".into()].into_iter().collect(),
            fields: [("labels".into(), format!("kitchen, {marked}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "names two things", date(2026, 8, 1))
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    let badge = world
        .reads
        .list_entities(None)
        .await
        .unwrap()
        .into_iter()
        .find(|entity| entity.id == marked)
        .unwrap()
        .badge
        .unwrap();
    import_legacy_fields(
        &world,
        &holder,
        &[
            ("owner_of", plain.as_str()),
            (
                "legacy",
                &format!(
                    "pantry, {}",
                    jojobot_domain::memory::marked_stored_handle(&badge)
                ),
            ),
        ],
    )
    .await;
    assert_log_links(
        world.reads.clone(),
        world.writer(),
        &holder,
        &plain,
        &marked,
        true,
    )
    .await;
    for fields in [
        vec![
            Field::listing("labels", ValueType::Reference),
            Field::listing("legacy", ValueType::Reference),
            Field::listing("owner_of", ValueType::Reference),
        ],
        vec![
            Field::new("labels", ValueType::Reference),
            Field::new("legacy", ValueType::Reference),
            Field::new("owner_of", ValueType::Reference),
        ],
        vec![
            Field::new("labels", ValueType::Text),
            Field::new("legacy", ValueType::Text),
            Field::new("owner_of", ValueType::Text),
        ],
    ] {
        world
            .writes
            .declare_type(DeclaredType::new("contract-legacy-links", fields), None)
            .await
            .unwrap();
        assert_log_links(
            world.reads.clone(),
            world.writer(),
            &holder,
            &plain,
            &marked,
            true,
        )
        .await;
        let replay = jojobot_adapters::testing::log_harness::LogHarness::boot_over(
            world.log().clone(),
            &Default::default(),
            &[],
        )
        .await;
        assert_log_links(
            replay.reads.clone(),
            replay.writer(),
            &holder,
            &plain,
            &marked,
            true,
        )
        .await;
        let replay = jojobot_adapters::testing::log_harness::LogHarness::boot_over(
            replay.log().clone(),
            &Default::default(),
            &[],
        )
        .await;
        assert_log_links(
            replay.reads.clone(),
            replay.writer(),
            &holder,
            &plain,
            &marked,
            true,
        )
        .await;
    }
}

/// Historical cells enter through the row importer, so an unmarked handle stays text.
pub(super) async fn import_legacy_fields(
    world: &jojobot_adapters::testing::log_harness::LogHarness,
    holder: &EntityId,
    fields: &[(&str, &str)],
) {
    use jojobot_domain::log::claims::{ClaimBody, FieldValue, KeyId, import};
    use jojobot_domain::memory::{FactStatus, Provenance, Standing, WriteClass};
    let home = world
        .reads
        .at(|state| state.resolve(holder.as_str()).unwrap().clone())
        .unwrap();
    let claim = ClaimBody {
        label: "f2".into(),
        home: home.clone(),
        content: "staged past the guard".into(),
        details: None,
        provenance: Provenance::Inference,
        standing: Standing::Open,
        status: FactStatus::Active,
        recorded_at: date(2026, 8, 1),
        happened_at: None,
        happened_through: None,
        stale_after: None,
        edge: None,
        derived_from: None,
        refs: vec![],
        stands_for: vec![],
        receipt: None,
        app: None,
        inserted_at: Some(jiff::Timestamp::now()),
    };
    let mut rows = import::Rows::default();
    rows.facts.push(import::FactRow {
        home: home.clone(),
        local: claim.label.clone(),
        head: claim,
        writes: vec![],
        event_kind: None,
    });
    for (key, value) in fields {
        let key = KeyId((*key).into());
        let ordinal = world
            .reads
            .at(|state| state.next_ordinal(&home, &key))
            .unwrap();
        rows.field_writes.push(import::FieldWriteRow {
            entity: home.clone(),
            key,
            ordinal,
            class: WriteClass::Own,
            write: FieldValue::Set((*value).into()),
            fact_home: home.clone(),
            fact_local: "f2".into(),
            fact_write_ordinal: None,
            written_at: None,
            targets: value
                .split(',')
                .filter_map(jojobot_domain::memory::stored_handle_id)
                .map(|id| jojobot_domain::log::ObjectId(id.to_string()))
                .collect(),
        });
    }
    world
        .submit_events(import::import(&rows).expect("the historical cells import"))
        .await;
}

pub(super) async fn assert_log_links(
    memory: jojobot_domain::log::claims::Reads,
    writer: jojobot_adapters::writer::Writer,
    holder: &EntityId,
    plain: &EntityId,
    marked: &EntityId,
    search: bool,
) {
    let claims = memory.recall(holder).await.unwrap();
    let linked: Vec<_> = claims
        .iter()
        .filter(|fact| fact.fields.contains_key("labels") || fact.fields.contains_key("legacy"))
        .collect();
    assert_eq!(linked.len(), 2);
    let expected: Vec<_> = linked.iter().map(|fact| fact.address()).collect();
    assert_eq!(
        claims
            .iter()
            .filter_map(|fact| fact.fields.get("owner_of"))
            .collect::<Vec<_>>(),
        vec![&plain.to_string()]
    );
    assert_eq!(
        memory.fields(holder).await.unwrap()["labels"],
        format!("kitchen, {marked}")
    );
    let doc = memory.scan_entity(holder).await.unwrap().unwrap();
    assert_eq!(doc.field_links.get("labels"), Some(&vec![marked.clone()]));
    assert!(!doc.field_links.contains_key("owner_of"));
    let referring = memory.referring_to(marked).await.unwrap();
    assert_eq!(
        referring
            .iter()
            .map(|fact| fact.address())
            .collect::<Vec<_>>(),
        expected
    );
    assert!(memory.referring_to(plain).await.unwrap().is_empty());
    let declared = memory.declared_types().await.unwrap();
    let keys = graph::reference_keys(&declared);
    let held = jojobot_domain::memory::entitlement::ranked(
        &referring,
        marked,
        date(2026, 8, 3),
        &keys,
        jojobot_domain::memory::entitlement::Widen::WhenEmpty,
    );
    assert_eq!(
        held.iter()
            .map(|held| held.fact.address())
            .collect::<Vec<_>>(),
        if keys.iter().any(|key| key == "labels") {
            expected.clone()
        } else {
            Vec::new()
        }
    );

    // Search reads the same imported field-link decisions as the scalar reads.
    if search {
        let indexed = Arc::new(IndexedMemory::over_reads(memory.clone(), writer.clone()).unwrap());
        indexed.rebuild().await.unwrap();
        let search = Retrieval::new(indexed.index(), vec![indexed]);
        for claim in &linked {
            let hits = search
                .search(&SearchQuery {
                    text: Some(claim.content.clone()),
                    subject: Some(holder.clone()),
                    edge: Some(EdgeFilter {
                        shape: None,
                        object: marked.clone(),
                    }),
                    ..Default::default()
                })
                .await
                .unwrap();
            let facts: Vec<_> = hits
                .iter()
                .filter_map(|hit| match hit {
                    Hit::Fact { fact, .. } => Some(fact),
                    _ => None,
                })
                .collect();
            assert_eq!(
                facts.iter().map(|fact| fact.address()).collect::<Vec<_>>(),
                vec![claim.address()]
            );
            assert_eq!(facts[0].field_handles(), vec![marked.clone()]);
        }
        let hits = search
            .search(&SearchQuery {
                edge: Some(EdgeFilter {
                    shape: None,
                    object: plain.clone(),
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(
            hits.is_empty(),
            "unmarked words draw no search posting: {hits:?}"
        );
    }

    let mut paths = vec![(Along::AnyEdge, true)];
    for key in ["labels", "legacy", "owner_of"] {
        if keys.iter().any(|declared| declared == key) {
            paths.push((Along::Relation(key.into()), key != "owner_of"));
        }
    }
    for (along, positive) in paths {
        for (root, direction, expected) in [
            (
                holder,
                Direction::Out,
                if positive {
                    vec![marked.clone()]
                } else {
                    vec![]
                },
            ),
            (
                marked,
                Direction::In,
                if positive {
                    vec![holder.clone()]
                } else {
                    vec![]
                },
            ),
            (plain, Direction::In, vec![]),
        ] {
            let mut query = GraphQuery::subject(root.clone());
            query.include.facts = true;
            query.follow = Some(Follow {
                along: along.clone(),
                direction: Some(direction),
                ..Follow::hop()
            });
            // The walk and scalar reads share the imported State.
            let answer = graph::walk(&memory, &[], &query).await.unwrap();
            assert_eq!(answer.objects.len(), 1);
            assert_eq!(
                answer.objects[0]
                    .connected
                    .iter()
                    .map(|object| object.entity.id.clone())
                    .collect::<Vec<_>>(),
                expected,
                "{root} {direction:?} {along:?}"
            );
        }
    }
}
