//! **The entity verbs spend the id of their call.** Each of add_entity, update_entity,
//! archive_entity, restore_entity and rename_entity commits its id in the batch of the
//! write: the ledger holds the id with the handle the write landed, a second write
//! under the same id is a conflict that appends nothing, and a write whose
//! acknowledgement was lost leaves the id unspent for that call and spent after the next start.

use jojobot_domain::testing::*;
use std::future::Future;
use std::pin::Pin;

use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::{Fault, FaultLog};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::request;

use super::{a_bot_and_homer, a_call, batches, landed_under_alpha};
use crate::testing::log_harness::LogHarness;

type Call<'a> = Pin<Box<dyn Future<Output = Result<(), MemoryError>> + 'a>>;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

/// A log holding the bot, `person:homer`, and `person:marge` archived, so every verb
/// has a thing to act on.
async fn with_homer_and_an_archived_marge() -> (Writes, LogHarness) {
    let (world, _) = a_bot_and_homer().await;
    let writes = world.writes.clone();
    writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await
        .expect("marge commits");
    writes
        .archive_entity(&id("person:marge"), "a duplicate", None)
        .await
        .expect("marge is archived");
    (writes, world)
}

/// **Spend case.** `first` spends the id `alpha` and the ledger holds `handle` for it;
/// `second` is a different write under the same id and is a conflict that appends
/// nothing.
async fn spends<'a>(world: &LogHarness, handle: &str, first: Call<'a>, second: Call<'a>) {
    let scope = a_call("alpha");
    request::within(scope.clone(), first)
        .await
        .expect("the write commits");
    assert!(scope.spent().is_some(), "the call's id is spent");
    let landed = landed_under_alpha(world).expect("the ledger holds the id");
    assert!(
        landed.contains(handle),
        "the ledger holds what the write landed: {landed}"
    );
    let before = batches(world).await;
    let again = request::within(a_call("alpha"), second).await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second write under a spent id is a conflict: {again:?}"
    );
    assert_eq!(
        batches(world).await,
        before,
        "the refused write appended nothing"
    );
}

/// Send `first` as `alpha` over a log that keeps it and loses the answer, then start again.
/// The server ends on a write whose end nobody knows, so the resend meets the next start.
async fn lost_then_started_again(world: &LogHarness, first: Call<'_>) -> LogHarness {
    let before = batches(world).await;
    world.log().inject(Fault::LandedWithNoFence).await;
    let scope = a_call("alpha");
    let lost = request::within(scope.clone(), first).await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(
        scope.spent().is_none(),
        "the id stays unspent for this call"
    );
    assert_eq!(
        batches(world).await,
        before + 1,
        "the lost write landed once"
    );
    LogHarness::boot_over(world.log().clone(), &Default::default(), &[]).await
}

fn renamed(w: &Writes, from: &str, to: &str) -> Call<'static> {
    let (w, from, to) = (w.clone(), id(from), id(to));
    Box::pin(async move {
        w.rename_entity(
            &from,
            &to,
            None,
            jiff::civil::date(2026, 11, 1),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .map(|_| ())
    })
}

fn added(w: &Writes, handle: &str, name: &str) -> Call<'static> {
    let (w, handle, name) = (w.clone(), id(handle), name.to_string());
    Box::pin(async move {
        w.add_entity(NewEntity::new(handle, name, "fixture"))
            .await
            .map(|_| ())
    })
}

fn updated(w: &Writes, handle: &str, name: &str) -> Call<'static> {
    let (w, handle, name) = (w.clone(), id(handle), name.to_string());
    Box::pin(async move {
        w.update_entity(&handle, build_entity_patch().with_name(Some(name)))
            .await
            .map(|_| ())
    })
}

fn archived(w: &Writes, handle: &str) -> Call<'static> {
    let (w, handle) = (w.clone(), id(handle));
    Box::pin(async move {
        w.archive_entity(&handle, "a duplicate", None)
            .await
            .map(|_| ())
    })
}

fn restored(w: &Writes, handle: &str) -> Call<'static> {
    let (w, handle) = (w.clone(), id(handle));
    Box::pin(async move { w.restore_entity(&handle, None, None).await.map(|_| ()) })
}

#[tokio::test]
async fn add_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    spends(
        &world,
        "person:lisa",
        added(&writes, "person:lisa", "Lisa"),
        added(&writes, "person:bart", "Bart"),
    )
    .await;
}

#[tokio::test]
async fn update_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    spends(
        &world,
        "person:homer",
        updated(&writes, "person:homer", "Homer J"),
        updated(&writes, "person:homer", "Homer K"),
    )
    .await;
}

#[tokio::test]
async fn archive_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    spends(
        &world,
        "person:homer",
        archived(&writes, "person:homer"),
        restored(&writes, "person:marge"),
    )
    .await;
}

#[tokio::test]
async fn restore_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    spends(
        &world,
        "person:marge",
        restored(&writes, "person:marge"),
        archived(&writes, "person:homer"),
    )
    .await;
}

#[tokio::test]
async fn rename_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    spends(
        &world,
        "person:krusty",
        renamed(&writes, "person:homer", "person:krusty"),
        archived(&writes, "person:krusty"),
    )
    .await;
}

#[tokio::test]
async fn an_update_whose_outcome_is_unknown_answers_its_resend_as_a_repeat() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let next = lost_then_started_again(&world, updated(&writes, "person:homer", "Homer J")).await;
    let before = batches(&next).await;
    let again = request::within(
        a_call("alpha"),
        updated(&next.writes, "person:homer", "Homer J"),
    )
    .await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {again:?}"
    );
    let landed = landed_under_alpha(&next).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains("person:homer"), "{landed}");
    assert_eq!(batches(&next).await, before, "the resend appended nothing");
}

#[tokio::test]
async fn an_add_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let next = lost_then_started_again(&world, added(&writes, "person:lisa", "Lisa")).await;
    let before = batches(&next).await;
    let _ = request::within(a_call("alpha"), added(&next.writes, "person:lisa", "Lisa")).await;
    let landed = landed_under_alpha(&next).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains("person:lisa"), "{landed}");
    assert_eq!(batches(&next).await, before, "the resend appended nothing");
}

#[tokio::test]
async fn an_archive_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let next = lost_then_started_again(&world, archived(&writes, "person:homer")).await;
    let before = batches(&next).await;
    let _ = request::within(a_call("alpha"), archived(&next.writes, "person:homer")).await;
    let landed = landed_under_alpha(&next).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains("person:homer"), "{landed}");
    assert_eq!(batches(&next).await, before, "the resend appended nothing");
}

#[tokio::test]
async fn a_restore_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let next = lost_then_started_again(&world, restored(&writes, "person:marge")).await;
    let before = batches(&next).await;
    let _ = request::within(a_call("alpha"), restored(&next.writes, "person:marge")).await;
    let landed = landed_under_alpha(&next).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains("person:marge"), "{landed}");
    assert_eq!(batches(&next).await, before, "the resend appended nothing");
}

#[tokio::test]
async fn a_restore_whose_commit_failed_writes_nothing_and_its_resend_restores_once() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let before = batches(&world).await;

    world.log().inject(Fault::BetweenMembers).await;
    let scope = a_call("alpha");
    let failed = request::within(scope.clone(), restored(&writes, "person:marge")).await;
    assert!(failed.is_err(), "{failed:?}");
    assert!(scope.spent().is_none(), "the id stays unspent");
    assert_eq!(batches(&world).await, before, "nothing was written");
    assert!(
        landed_under_alpha(&world).is_none(),
        "the ledger holds no id"
    );

    request::within(a_call("alpha"), restored(&writes, "person:marge"))
        .await
        .expect("the resend restores");
    assert_eq!(batches(&world).await, before + 1, "restored once");
}

#[tokio::test]
async fn a_rename_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, world) = with_homer_and_an_archived_marge().await;
    let next =
        lost_then_started_again(&world, renamed(&writes, "person:homer", "person:krusty")).await;
    let before = batches(&next).await;
    let _ = request::within(
        a_call("alpha"),
        renamed(&next.writes, "person:homer", "person:krusty"),
    )
    .await;
    let landed = landed_under_alpha(&next).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains("person:krusty"), "{landed}");
    assert_eq!(batches(&next).await, before, "the resend appended nothing");
}
