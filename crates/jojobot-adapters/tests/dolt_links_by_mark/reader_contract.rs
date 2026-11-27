use super::*;

#[tokio::test]
async fn unmarked_person_alpha_links_nowhere_in_the_fake_after_rename_and_reuse() {
    let world =
        jojobot_adapters::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let [holder, plain, marked] = [
        "thing:contract-links-holder",
        "person:alpha",
        "work:contract-links-beta",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [(&holder, "Holder"), (&plain, "Earlier"), (&marked, "Beta")] {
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
            fields: [("labels".into(), format!("kitchen, {marked}"))].into(),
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
    readers::import_legacy_fields(
        &world,
        &holder,
        &[
            ("owner_of", plain.as_str()),
            ("legacy", &format!("pantry, {plain}, {MARK}{badge}")),
        ],
    )
    .await;
    world
        .writes
        .declare_type(
            DeclaredType::new(
                "contract-legacy-links",
                ["labels", "legacy", "owner_of"]
                    .map(|key| Field::listing(key, ValueType::Reference))
                    .to_vec(),
            ),
            None,
        )
        .await
        .unwrap();
    readers::assert_log_links(
        world.reads.clone(),
        world.writer(),
        &holder,
        &plain,
        &marked,
        true,
    )
    .await;
    world
        .writes
        .rename_entity(
            &plain,
            &EntityId("person:gamma".into()),
            None,
            date(2026, 8, 2),
            Default::default(),
            None,
        )
        .await
        .unwrap()
        .written()
        .expect("the rename fixture has no name collision");
    let before_reuse = world
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find_map(|fact| fact.fields.get("legacy").cloned());
    assert_eq!(before_reuse, Some(format!("pantry, {plain}, {marked}")));
    world
        .writes
        .add_entity(NewEntity::new(
            plain.clone(),
            "Replacement",
            "contract-fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let legacy = world
        .reads
        .recall(&holder)
        .await
        .unwrap()
        .into_iter()
        .find_map(|fact| fact.fields.get("legacy").cloned());
    assert_eq!(legacy, Some(format!("pantry, {plain}, {marked}")));
    readers::assert_log_links(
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
    readers::assert_log_links(
        replay.reads.clone(),
        replay.writer(),
        &holder,
        &plain,
        &marked,
        true,
    )
    .await;
}

/// An older negative decision survives declarations, every reader and a real
/// restart. The marked item beside it is the positive control.
#[tokio::test]
async fn unmarked_person_alpha_links_nowhere_before_and_after_a_store_restart() {
    const DATABASE: &str = "links_by_mark_reader_contract";
    let scratch = Scratch::new(DATABASE);
    let mut store = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let mut pool = migrated_database(&store, DATABASE).await.unwrap();
    migrate::run(&pool).await.unwrap();
    let memory = DoltMemory::open(pool.clone());
    let [holder, plain, marked] = [
        "thing:contract-links-holder",
        "person:alpha",
        "work:contract-links-beta",
    ]
    .map(|id| EntityId(id.into()));
    for (id, name) in [&holder, &plain, &marked]
        .into_iter()
        .zip(["Holder", "Alpha", "Beta"])
    {
        jojobot_adapters::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(id.clone(), name, "contract-fixture"),
        )
        .await
        .expect("the legacy entity row is seeded");
    }
    memory
        .seed_capture(NewFact {
            sets: ["owner_of".into(), "labels".into()].into_iter().collect(),
            fields: [
                ("owner_of".into(), plain.to_string()),
                ("labels".into(), format!("kitchen, {marked}")),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(holder.clone(), "names two things", date(2026, 8, 1))
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    memory
        .seed_capture(NewFact {
            fields: [("legacy".into(), format!("pantry, {marked}"))]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "separate marked claim", date(2026, 8, 1))
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    let holder_badge = badge_of(&pool, holder.as_str()).await;
    let plain_badge = badge_of(&pool, plain.as_str()).await;
    let marked_badge = badge_of(&pool, marked.as_str()).await;
    sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'owner_of'")
        .bind(plain.as_str())
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM field_link WHERE entity = ? AND `key` = 'owner_of'")
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .unwrap();
    let legacy = format!("pantry, {plain}, {MARK}{marked_badge}");
    sqlx::query("UPDATE field_write SET value = ? WHERE entity = ? AND `key` = 'legacy'")
        .bind(&legacy)
        .bind(&holder_badge)
        .execute(&pool)
        .await
        .unwrap();
    // The historical reference declaration is part of the imported rows.
    let declared = DeclaredType::new(
        "contract-legacy-links",
        ["labels", "legacy", "owner_of"]
            .map(|key| Field::listing(key, ValueType::Reference))
            .to_vec(),
    );
    let mut tx = pool.begin().await.unwrap();
    for (ordinal, field) in declared.fields.iter().enumerate() {
        sqlx::query(
            "INSERT INTO type_field (type_name, key_name, ordinal, holds, folds, origin, owner, required, one_of, must)
             VALUES (?, ?, ?, ?, ?, ?, 'type', ?, ?, ?)",
        )
        .bind(&declared.name)
        .bind(&field.key)
        .bind(ordinal as i64 + 1)
        .bind(field.holds_token())
        .bind(field.folds.as_token())
        .bind(declared.origin.as_token())
        .bind(field.required)
        .bind(field.one_of_cell())
        .bind(declared.must.as_deref())
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    for restarted in [false, true] {
        if restarted {
            pool.close().await;
            store.stop().await;
            store = Dolt::start(&scratch.0, free_port()).await.unwrap();
            pool = store.database(DATABASE).await.unwrap();
        }
        let rows = link_rows(&pool).await;
        assert_eq!(rows.iter().filter(|row| row.3 == plain_badge).count(), 0);
        assert_eq!(rows.iter().filter(|row| row.3 == marked_badge).count(), 2);
        assert_eq!(
            stored(&pool, &holder_badge, "owner_of").await,
            "person:alpha"
        );
        assert_eq!(stored(&pool, &holder_badge, "legacy").await, legacy);
        let world = jojobot_adapters::testing::TestStore::over_begun_log(
            &pool,
            std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled()),
        )
        .await;
        readers::assert_log_links(
            world.reads.clone(),
            world.writer(),
            &holder,
            &plain,
            &marked,
            false,
        )
        .await;
        world.rebuild().await.unwrap();
        readers::assert_log_links(
            world.reads.clone(),
            world.writer(),
            &holder,
            &plain,
            &marked,
            false,
        )
        .await;
    }
    pool.close().await;
    store.stop().await;
}
