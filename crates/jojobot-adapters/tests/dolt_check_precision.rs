//! Folded entity reads follow a survivor's current handle over the log.

use jiff::civil::date;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_domain::memory::{EntityId, NewEntity, Override};

#[tokio::test]
async fn a_scan_of_a_merged_thing_serves_the_survivor_under_its_current_handle() {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    for (handle, name) in [
        ("bot:sigma", "Sigma"),
        ("person:krusty", "Krusty"),
        ("person:skinner", "Skinner"),
    ] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .expect("the thing is added")
            .written()
            .expect("the name is distinct");
    }
    let folded = EntityId("person:skinner".into());
    let survivor = EntityId("person:krusty".into());
    world
        .writes
        .merge(
            &folded,
            &survivor,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("the merge lands");
    let before = world
        .reads
        .scan_entity(&folded)
        .await
        .expect("the folded document reads")
        .and_then(|doc| doc.entity)
        .expect("the forwarding entity remains");
    assert_eq!(
        before.merged_into.as_ref().map(EntityId::as_str),
        Some("person:krusty")
    );
    world
        .writes
        .rename_entity(
            &survivor,
            &EntityId("person:nelson".into()),
            None,
            date(2026, 9, 3),
            Override::none(),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("the new handle is distinct");
    let listed = world
        .reads
        .list_entities(None)
        .await
        .expect("the index lists")
        .into_iter()
        .find(|entity| entity.id == folded)
        .expect("the folded entity remains listed");
    assert_eq!(
        listed.merged_into.as_ref().map(EntityId::as_str),
        Some("person:nelson"),
        "the listing serves the survivor's renamed handle"
    );
    let scanned = world
        .reads
        .scan_entity(&folded)
        .await
        .expect("the scan answers")
        .and_then(|doc| doc.entity)
        .expect("the scan names the folded entity");
    assert_eq!(scanned.id.as_str(), "person:skinner");
    assert_eq!(
        scanned.merged_into.as_ref().map(EntityId::as_str),
        Some("person:nelson"),
        "the scan serves the survivor's renamed handle"
    );
}
