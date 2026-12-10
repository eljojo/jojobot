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
