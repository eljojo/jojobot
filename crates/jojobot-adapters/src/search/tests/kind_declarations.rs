//! A declaration that reuses the name of a kind changes the fold of every thing of that
//! kind, so the next scan reads the fields under it.

use super::*;

/// The same two historical values, written and indexed through the log.
async fn a_log_thing_with_two_laps() -> (
    crate::testing::log_harness::LogHarness,
    IndexedMemory,
    EntityId,
) {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let thing = EntityId("thing:alpha".into());
    harness
        .writes
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    for (words, day) in [("lap one", 1), ("lap two", 2)] {
        harness
            .writes
            .capture(
                build_new_fact(thing.clone(), words, date(2026, 9, day))
                    .with_fields(BTreeMap::from([("laps".into(), "1".into())]))
                    .with_sets(["laps".into()].into_iter().collect()),
            )
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let indexed = harness.indexed().await;
    (harness, indexed, thing)
}

/// **A kind declared with a counter key sums it**, over the writes made before it.
#[tokio::test]
async fn a_kind_declaration_changes_what_the_next_scan_folds() {
    let (harness, indexed, thing) = a_log_thing_with_two_laps().await;
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("1"));
    harness
        .writes
        .declare_type(
            DeclaredType::shipped(
                "thing",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await
        .expect("declare ok");
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("2"));
}

/// What a search's scan serves for `laps` on the thing.
async fn laps_served(indexed: &IndexedMemory, thing: &EntityId) -> Option<String> {
    let scanned = indexed.rebuild_scanned().await.expect("the scan reads");
    scanned
        .iter()
        .find(|d| d.entity.as_ref().is_some_and(|e| &e.id == thing))
        .and_then(|d| d.fields.get("laps").cloned())
}
