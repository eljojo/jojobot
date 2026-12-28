//! **The entity verbs spend the id of their call.** Each of add_entity, update_entity,
//! archive_entity, restore_entity and rename_entity commits its id in the batch of the
//! write: the ledger holds the id with the handle the write landed, a second write
//! under the same id is a conflict that appends nothing, and a write whose
//! acknowledgement was lost leaves the id unspent for that call.

use jojobot_domain::testing::*;
use std::future::Future;
use std::pin::Pin;

use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};
use jojobot_domain::request;

use super::Seam;
use super::logstore_tests::{a_call, landed_under_alpha, writes_with_a_bot_and_homer};

type Call<'a> = Pin<Box<dyn Future<Output = Result<(), MemoryError>> + 'a>>;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn batches(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// A log holding the bot, `person:homer`, and `person:marge` archived, so every verb
/// has a thing to act on.
async fn with_homer_and_an_archived_marge() -> (Writes, std::sync::Arc<Seam>, InMemoryLog) {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await
        .expect("marge commits");
    writes
        .archive_entity(&id("person:marge"), "a duplicate", None)
        .await
        .expect("marge is archived");
    (writes, seam, log)
}

/// **Spend case.** `first` spends the id `alpha` and the ledger holds `handle` for it;
/// `second` is a different write under the same id and is a conflict that appends
/// nothing.
async fn spends<'a>(
    seam: &Seam,
    log: &InMemoryLog,
    handle: &str,
    first: Call<'a>,
    second: Call<'a>,
) {
    let scope = a_call("alpha");
    request::within(scope.clone(), first)
        .await
        .expect("the write commits");
    assert!(scope.spent().is_some(), "the call's id is spent");
    let landed = landed_under_alpha(seam).expect("the ledger holds the id");
    assert!(
        landed.contains(handle),
        "the ledger holds what the write landed: {landed}"
    );
    let before = batches(log).await;
    let again = request::within(a_call("alpha"), second).await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "a second write under a spent id is a conflict: {again:?}"
    );
    assert_eq!(
        batches(log).await,
        before,
        "the refused write appended nothing"
    );
}

/// **Unknown outcome.** The log took the write and the seam does not know: the id
/// stays unspent for this call, and the writer settles in its own job and the resend finds the id spent.
async fn resent<'a>(
    seam: &Seam,
    log: &InMemoryLog,
    handle: &str,
    first: Call<'a>,
    resend: Call<'a>,
) {
    log.inject(Fault::LandedWithNoFence).await;
    let scope = a_call("alpha");
    let lost = request::within(scope.clone(), first).await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(
        scope.spent().is_none(),
        "the id stays unspent for this call"
    );
    assert!(
        !seam.behind(),
        "the writer settled the unknown outcome in its own job"
    );

    let again = request::within(a_call("alpha"), resend).await;
    assert!(
        matches!(again, Err(MemoryError::Conflict)),
        "the resend finds the id spent: {again:?}"
    );
    let landed = landed_under_alpha(seam).expect("the ledger holds the id");
    assert!(landed.contains(handle), "{landed}");
}

/// **Unknown outcome, for a write that cannot be decided twice.** The request layer
/// answers a resend of such a verb from the ledger before the verb runs, so the handle is
/// asked only for what is its own: the write that was lost landed once with its receipt,
/// and the resend appends nothing.
async fn lost_once<'a>(
    seam: &Seam,
    log: &InMemoryLog,
    handle: &str,
    first: Call<'a>,
    resend: Call<'a>,
) {
    let before = batches(log).await;
    log.inject(Fault::LandedWithNoFence).await;
    let scope = a_call("alpha");
    let lost = request::within(scope.clone(), first).await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(
        scope.spent().is_none(),
        "the id stays unspent for this call"
    );
    assert!(
        !seam.behind(),
        "the writer settled the unknown outcome in its own job"
    );

    let _ = request::within(a_call("alpha"), resend).await;
    let landed = landed_under_alpha(seam).expect("the ledger holds the id the lost write spent");
    assert!(landed.contains(handle), "{landed}");
    assert_eq!(
        batches(log).await,
        before + 1,
        "the lost write landed once and the resend appended nothing"
    );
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
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    spends(
        &seam,
        &log,
        "person:lisa",
        added(&writes, "person:lisa", "Lisa"),
        added(&writes, "person:bart", "Bart"),
    )
    .await;
}

#[tokio::test]
async fn update_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    spends(
        &seam,
        &log,
        "person:homer",
        updated(&writes, "person:homer", "Homer J"),
        updated(&writes, "person:homer", "Homer K"),
    )
    .await;
}

#[tokio::test]
async fn archive_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    spends(
        &seam,
        &log,
        "person:homer",
        archived(&writes, "person:homer"),
        restored(&writes, "person:marge"),
    )
    .await;
}

#[tokio::test]
async fn restore_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    spends(
        &seam,
        &log,
        "person:marge",
        restored(&writes, "person:marge"),
        archived(&writes, "person:homer"),
    )
    .await;
}

#[tokio::test]
async fn rename_entity_spends_the_id_of_its_call_in_the_batch_of_the_write() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    spends(
        &seam,
        &log,
        "person:krusty",
        renamed(&writes, "person:homer", "person:krusty"),
        archived(&writes, "person:krusty"),
    )
    .await;
}

#[tokio::test]
async fn an_update_whose_outcome_is_unknown_answers_its_resend_as_a_repeat() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    resent(
        &seam,
        &log,
        "person:homer",
        updated(&writes, "person:homer", "Homer J"),
        updated(&writes, "person:homer", "Homer J"),
    )
    .await;
}

#[tokio::test]
async fn an_add_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    lost_once(
        &seam,
        &log,
        "person:lisa",
        added(&writes, "person:lisa", "Lisa"),
        added(&writes, "person:lisa", "Lisa"),
    )
    .await;
}

#[tokio::test]
async fn an_archive_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    lost_once(
        &seam,
        &log,
        "person:homer",
        archived(&writes, "person:homer"),
        archived(&writes, "person:homer"),
    )
    .await;
}

#[tokio::test]
async fn a_restore_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    lost_once(
        &seam,
        &log,
        "person:marge",
        restored(&writes, "person:marge"),
        restored(&writes, "person:marge"),
    )
    .await;
}

#[tokio::test]
async fn a_restore_whose_commit_failed_writes_nothing_and_its_resend_restores_once() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    let before = batches(&log).await;

    log.inject(Fault::BetweenMembers).await;
    let scope = a_call("alpha");
    let failed = request::within(scope.clone(), restored(&writes, "person:marge")).await;
    assert!(failed.is_err(), "{failed:?}");
    assert!(scope.spent().is_none(), "the id stays unspent");
    assert_eq!(batches(&log).await, before, "nothing was written");
    assert!(
        landed_under_alpha(&seam).is_none(),
        "the ledger holds no id"
    );

    request::within(a_call("alpha"), restored(&writes, "person:marge"))
        .await
        .expect("the resend restores");
    assert_eq!(batches(&log).await, before + 1, "restored once");
}

#[tokio::test]
async fn a_rename_whose_outcome_is_unknown_landed_once_with_its_receipt() {
    let (writes, seam, log) = with_homer_and_an_archived_marge().await;
    lost_once(
        &seam,
        &log,
        "person:krusty",
        renamed(&writes, "person:homer", "person:krusty"),
        renamed(&writes, "person:homer", "person:krusty"),
    )
    .await;
}
