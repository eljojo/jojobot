//! **Reads answers listings, rename history and moved addresses from the claims State.**
//! The writes travel the log path that updates that State.

use super::*;
use crate::testing::log_harness::LogHarness;
use jiff::civil::date;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::Override;
use jojobot_domain::memory::{NewEntity, NewFact};

fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

async fn add(writes: &Writes, id: &EntityId) {
    writes
        .add_entity(NewEntity::new(id.clone(), &id.0, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

async fn rename(writes: &Writes, from: &EntityId, to: &EntityId) {
    writes
        .rename_entity(from, to, None, date(2026, 9, 2), Override::none(), None)
        .await
        .expect("renamed")
        .written()
        .expect("not blocked");
}

async fn merge(writes: &Writes, folded_in: &EntityId, survivor: &EntityId) {
    writes
        .merge(
            folded_in,
            survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");
}

/// **A rename and a merge reach the next listing and the former-handle history.**
/// Reads serves the State that holds both writes, without a Memory listing route.
#[tokio::test]
async fn a_rename_and_a_merge_reach_the_next_listing_with_no_read_of_the_stores_lists() {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    let (alpha, homer, marge, lisa) = (
        person("alpha"),
        person("homer"),
        person("marge"),
        person("lisa"),
    );
    for id in [&alpha, &homer, &marge] {
        add(&harness.writes, id).await;
    }
    rename(&harness.writes, &alpha, &lisa).await;
    merge(&harness.writes, &homer, &marge).await;

    let listed = harness.reads.list_entities(None).await.expect("lists");
    let ids: Vec<&EntityId> = listed.iter().map(|row| &row.id).collect();
    assert!(ids.contains(&&lisa), "the renamed thing is listed: {ids:?}");
    assert!(!ids.contains(&&alpha), "the old handle is not: {ids:?}");
    let folded_row = listed.iter().find(|row| row.id == homer).expect("kept");
    assert_eq!(folded_row.merged_into.as_ref(), Some(&marge));
    let former = harness.reads.former_handles().await.expect("history");
    assert!(
        former.iter().any(|f| f.former == alpha),
        "the rename history names the old handle: {former:?}"
    );
}

/// **An address under a handle a thing wore, and under a thing merged away, is
/// followed to where the claim is now.** The thing is renamed and then merged into
/// another, and the claim is asked for by the first handle it wore: the rename
/// history finds the thing, and the merge events find where its claims went.
///
/// This case guards the State read that replaced the image's.
#[tokio::test]
async fn an_address_under_a_former_handle_follows_the_thing_through_a_merge() {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    let (alpha, renamed, survivor) = (person("alpha"), person("lisa"), person("marge"));
    add(&harness.writes, &alpha).await;
    add(&harness.writes, &survivor).await;
    let claim = harness
        .writes
        .capture(NewFact::about(
            alpha.clone(),
            "plays chess",
            date(2026, 9, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    rename(&harness.writes, &alpha, &renamed).await;
    merge(&harness.writes, &renamed, &survivor).await;

    let asked = FactAddress::new(alpha.clone(), claim.id.clone());
    let moved = harness
        .reads
        .moved_address(&asked)
        .await
        .expect("followed")
        .expect("the claim was moved by the merge");
    assert_eq!(moved.home, survivor, "the claim is on the survivor now");
    let served = harness.reads.recall(&survivor).await.expect("recall ok");
    assert!(
        served.iter().any(|fact| fact.address() == moved),
        "the moved address names a claim the survivor serves: {served:?}"
    );
}

#[tokio::test]
async fn a_numbered_rename_refreshes_the_members_reference_holders() {
    let harness = LogHarness::boot(&Default::default(), &[]).await;
    let memory = crate::testing::log_memory::LogMemory::of(&harness);
    jojobot_domain::memory::testing::contract::typed_kinds::b5_numbered_rename(&memory).await;
}
