//! **The layers that follow the log are told once for each write that landed.** A handle
//! over the seam's port carries a recording hook; each verb of the log path is run and the
//! hook is read: which verb, which things it touched, whether a handle moved. A write that
//! was refused, or whose outcome is not known, tells nothing.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jojobot_domain::log::claims::{AfterAppend, Landed, Writes};
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::memory::{
    EntityId, EntityPatch, Guarded, MemoryError, NewEntity, NewFact, Override,
};

use super::Seam;
use super::logstore_tests::writes_with_a_bot_and_homer;

#[derive(Default)]
struct Recorder(Mutex<Vec<Landed>>);

impl Recorder {
    fn taken(&self) -> Vec<Landed> {
        std::mem::take(&mut *self.0.lock().expect("the record"))
    }
}

#[async_trait]
impl AfterAppend for Recorder {
    async fn landed(&self, landed: &Landed) {
        self.0.lock().expect("the record").push(landed.clone());
    }
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

/// A handle with the hook, over a log holding the bot and `person:homer`.
async fn watched() -> (Writes, Arc<Recorder>, Arc<Seam>, InMemoryLog) {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    let recorder = Arc::new(Recorder::default());
    (
        writes.with_after_append(recorder.clone()),
        recorder,
        seam,
        log,
    )
}

fn only(mut landed: Vec<Landed>) -> Landed {
    assert_eq!(landed.len(), 1, "told once: {landed:?}");
    landed.remove(0)
}

fn handles(landed: &Landed) -> Vec<&str> {
    landed.touched.iter().map(EntityId::as_str).collect()
}

async fn add(writes: &Writes, handle: &str, name: &str) {
    writes
        .add_entity(NewEntity::new(id(handle), name, "fixture"))
        .await
        .expect("the thing commits");
}

#[tokio::test]
async fn add_entity_tells_the_thing_it_made() {
    let (writes, recorder, ..) = watched().await;
    add(&writes, "person:marge", "Marge").await;
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "add_entity");
    assert_eq!(handles(&landed), vec!["person:marge"]);
    assert!(!landed.names_changed);
}

#[tokio::test]
async fn update_and_archive_and_restore_tell_the_thing_they_changed() {
    let (writes, recorder, ..) = watched().await;
    let homer = id("person:homer");
    writes
        .update_entity(
            &homer,
            EntityPatch {
                name: Some("Homer J".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the edit commits");
    writes
        .archive_entity(&homer, "a duplicate", None)
        .await
        .expect("the archive commits");
    writes
        .restore_entity(&homer, None, None)
        .await
        .expect("the restore commits");
    let told = recorder.taken();
    let verbs: Vec<&str> = told.iter().map(|landed| landed.verb).collect();
    assert_eq!(
        verbs,
        vec!["update_entity", "archive_entity", "restore_entity"]
    );
    for landed in &told {
        assert_eq!(handles(landed), vec!["person:homer"], "{landed:?}");
        assert!(!landed.names_changed);
    }
}

#[tokio::test]
async fn rename_tells_both_names_and_that_a_handle_moved() {
    let (writes, recorder, ..) = watched().await;
    writes
        .rename_entity(
            &id("person:homer"),
            &id("person:krusty"),
            None,
            day(),
            Override::none(),
            None,
        )
        .await
        .expect("the rename commits");
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "rename_entity");
    assert!(landed.names_changed);
    let held = handles(&landed);
    assert!(
        held.contains(&"person:homer") && held.contains(&"person:krusty"),
        "{held:?}"
    );
}

#[tokio::test]
async fn set_prose_tells_the_thing_it_wrote_on() {
    let (writes, recorder, ..) = watched().await;
    writes
        .set_prose(&id("person:homer"), "Keeps bees.", None)
        .await
        .expect("the page commits");
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "set_prose");
    assert_eq!(handles(&landed), vec!["person:homer"]);
}

#[tokio::test]
async fn a_claim_tells_the_thing_it_is_about() {
    let (writes, recorder, ..) = watched().await;
    let homer = id("person:homer");
    let fact = writes
        .capture(NewFact::about(homer.clone(), "likes donuts", day()))
        .await
        .expect("the claim commits")
        .written()
        .expect("nothing blocks it");
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "capture");
    assert_eq!(handles(&landed), vec!["person:homer"]);

    writes
        .update_fact(
            &fact.address(),
            jojobot_domain::memory::FactPatch {
                content: Some("likes pearls".into()),
                ..Default::default()
            },
            &id("bot:homer"),
        )
        .await
        .expect("the edit commits");
    assert_eq!(only(recorder.taken()).verb, "update_fact");

    writes
        .retract(&fact.address(), None, day(), &id("bot:homer"), None)
        .await
        .expect("the retraction commits");
    assert_eq!(only(recorder.taken()).verb, "retract");
}

#[tokio::test]
async fn the_verbs_that_write_a_thing_and_a_claim_tell_once() {
    let (writes, recorder, ..) = watched().await;
    let marge = id("person:marge");
    writes
        .add_entity_with_first_claim(
            NewEntity::new(marge.clone(), "Marge", "fixture"),
            NewFact::about(marge.clone(), "Keeps bees.", day()),
        )
        .await
        .expect("the write commits");
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "add_entity_with_first_claim");
    assert_eq!(handles(&landed), vec!["person:marge"]);

    writes
        .update_entity_with_claim(
            &marge,
            EntityPatch {
                name: Some("Marge S".into()),
                ..Default::default()
            },
            NewFact::about(marge.clone(), "Likes blue.", day()),
        )
        .await
        .expect("the write commits");
    assert_eq!(only(recorder.taken()).verb, "update_entity_with_claim");
}

#[tokio::test]
async fn merge_tells_both_things_and_that_a_handle_moved() {
    let (writes, recorder, ..) = watched().await;
    add(&writes, "person:marge", "Marge").await;
    recorder.taken();
    writes
        .merge(
            &id("person:marge"),
            &id("person:homer"),
            None,
            day(),
            &id("bot:homer"),
            None,
        )
        .await
        .expect("the merge commits");
    let landed = only(recorder.taken());
    assert_eq!(landed.verb, "merge");
    assert!(landed.names_changed);
    assert!(handles(&landed).contains(&"person:homer"), "{landed:?}");
}

/// **A write that is refused tells nothing.**
#[tokio::test]
async fn a_refused_write_tells_nothing() {
    let (writes, recorder, ..) = watched().await;
    let refused = writes
        .archive_entity(&id("person:marge"), "no such thing", None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(recorder.taken().is_empty());
}

/// **A write whose outcome is not known tells nothing**, and a resend that finds it
/// landed does not tell either: the call that wrote it is the one that would have.
#[tokio::test]
async fn a_write_of_unknown_outcome_tells_nothing() {
    let (writes, recorder, _seam, log) = watched().await;
    log.inject(Fault::LostAcknowledgement).await;
    let lost = writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(recorder.taken().is_empty());
}

/// A write that blocks tells nothing either.
#[tokio::test]
async fn a_blocked_write_tells_nothing() {
    let (writes, recorder, ..) = watched().await;
    let blocked = writes
        .add_entity(NewEntity::new(
            id("person:homer-simpson"),
            "Homer Simpson",
            "fixture",
        ))
        .await
        .expect("a block is an answer");
    assert!(matches!(blocked, Guarded::Blocked { .. }), "{blocked:?}");
    assert!(recorder.taken().is_empty());
}
