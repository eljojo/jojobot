//! **The fold answers the listing, the rename history and the merge events from the
//! claims State, and a rename or a merge reads none of them again.** The store
//! beneath is counted by method name, so a case names the read that reached it.

use super::*;
use crate::counted::Counted;
use jiff::civil::date;
use jojobot_domain::memory::Override;
use jojobot_domain::memory::testing::InMemoryMemory;

fn person(slug: &str) -> EntityId {
    EntityId::person(format!("person:{slug}"))
}

/// A folded store over a counted fake, with the fake lending its claims State.
async fn folded_over_a_counted_fake() -> (Folded, Arc<Counted>) {
    let store = Arc::new(InMemoryMemory::booted());
    let counted = Arc::new(Counted::new(store));
    let folded = Folded::new(counted.clone());
    folded.rebuild().await.expect("an empty store fills");
    (folded, counted)
}

async fn add(folded: &Folded, id: &EntityId) {
    folded
        .add_entity(NewEntity::new(id.clone(), &id.0, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

async fn rename(folded: &Folded, from: &EntityId, to: &EntityId) {
    folded
        .rename_entity(from, to, None, date(2026, 9, 2), Override::none(), None)
        .await
        .expect("renamed")
        .written()
        .expect("not blocked");
}

async fn merge(folded: &Folded, folded_in: &EntityId, survivor: &EntityId) {
    folded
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

/// **A rename and a merge reach the next listing with no read of the store's
/// lists.** The claims State holds both writes, so the listing, the rename history
/// and the merge events are read from it: a fold that read the three lists again
/// after each write would count them here.
#[tokio::test]
async fn a_rename_and_a_merge_reach_the_next_listing_with_no_read_of_the_stores_lists() {
    let (folded, counted) = folded_over_a_counted_fake().await;
    let (alpha, homer, marge, lisa) = (
        person("alpha"),
        person("homer"),
        person("marge"),
        person("lisa"),
    );
    for id in [&alpha, &homer, &marge] {
        add(&folded, id).await;
    }
    counted.reset();
    rename(&folded, &alpha, &lisa).await;
    merge(&folded, &homer, &marge).await;

    let listed = folded.list_entities(None).await.expect("lists");
    let ids: Vec<&EntityId> = listed.iter().map(|row| &row.id).collect();
    assert!(ids.contains(&&lisa), "the renamed thing is listed: {ids:?}");
    assert!(!ids.contains(&&alpha), "the old handle is not: {ids:?}");
    let folded_row = listed.iter().find(|row| row.id == homer).expect("kept");
    assert_eq!(folded_row.merged_into.as_ref(), Some(&marge));
    let former = folded.former_handles().await.expect("history");
    assert!(
        former.iter().any(|f| f.former == alpha),
        "the rename history names the old handle: {former:?}"
    );

    let seen = counted.seen();
    for read in ["list_entities", "former_handles", "merge_events"] {
        assert_eq!(seen.get(read), None, "{read}: {seen:?}");
    }
}

/// **An address under a handle a thing wore, and under a thing merged away, is
/// followed to where the claim is now.** The thing is renamed and then merged into
/// another, and the claim is asked for by the first handle it wore: the rename
/// history finds the thing, and the merge events find where its claims went.
///
/// This case guards the State read that replaced the image's. It also passes on the
/// image, so it is not a red-first case.
#[tokio::test]
async fn an_address_under_a_former_handle_follows_the_thing_through_a_merge() {
    let (folded, _) = folded_over_a_counted_fake().await;
    let (alpha, renamed, survivor) = (person("alpha"), person("lisa"), person("marge"));
    add(&folded, &alpha).await;
    add(&folded, &survivor).await;
    let claim = folded
        .capture(NewFact::about(
            alpha.clone(),
            "plays chess",
            date(2026, 9, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    rename(&folded, &alpha, &renamed).await;
    merge(&folded, &renamed, &survivor).await;

    let asked = FactAddress::new(alpha.clone(), claim.id.clone());
    let moved = folded
        .moved_address(&asked)
        .await
        .expect("followed")
        .expect("the claim was moved by the merge");
    assert_eq!(moved.home, survivor, "the claim is on the survivor now");
    let served = folded.recall(&survivor).await.expect("recall ok");
    assert!(
        served.iter().any(|fact| fact.address() == moved),
        "the moved address names a claim the survivor serves: {served:?}"
    );
}

#[tokio::test]
async fn a_numbered_rename_refreshes_the_members_reference_holders() {
    let folded = Folded::new(Arc::new(InMemoryMemory::booted()));
    folded.rebuild().await.expect("the fold fills");
    jojobot_domain::memory::testing::contract::typed_kinds::b5_numbered_rename(&folded).await;
}
