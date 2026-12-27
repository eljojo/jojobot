//! **The layers that follow the log are told once for each write that landed.** A handle
//! over the seam's port carries a recording hook; each verb of the log path is run and the
//! hook is read: which things it touched, whether a handle moved. A write that was refused, or
//! whose outcome is not known, tells nothing. Each call is told once to its end, whatever came
//! of it.

use jojobot_domain::testing::*;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::watch::{End, Landed, Operation, Rail, Watch, Watched};
use jojobot_domain::memory::{EntityId, Guarded, MemoryError, NewEntity, Override};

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
impl Watch for Recorder {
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
        writes.watched_by(Watched::by(recorder.clone())),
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
            build_entity_patch().with_name(Some("Homer J".into())),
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
    assert_eq!(told.len(), 3, "each write tells once: {told:?}");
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
    assert_eq!(handles(&landed), vec!["person:homer"]);
}

#[tokio::test]
async fn a_claim_tells_the_thing_it_is_about() {
    let (writes, recorder, ..) = watched().await;
    let homer = id("person:homer");
    let fact = writes
        .capture(build_new_fact(homer.clone(), "likes donuts", day()))
        .await
        .expect("the claim commits")
        .written()
        .expect("nothing blocks it");
    let landed = only(recorder.taken());
    assert_eq!(handles(&landed), vec!["person:homer"]);

    writes
        .update_fact(
            &fact.address(),
            build_fact_patch().with_content(Some("likes pearls".into())),
            &id("bot:homer"),
        )
        .await
        .expect("the edit commits");
    assert_eq!(handles(&only(recorder.taken())), vec!["person:homer"]);

    writes
        .retract(&fact.address(), None, day(), &id("bot:homer"), None)
        .await
        .expect("the retraction commits");
    assert_eq!(handles(&only(recorder.taken())), vec!["person:homer"]);
}

#[tokio::test]
async fn the_verbs_that_write_a_thing_and_a_claim_tell_once() {
    let (writes, recorder, ..) = watched().await;
    let marge = id("person:marge");
    writes
        .add_entity_with_first_claim(
            NewEntity::new(marge.clone(), "Marge", "fixture"),
            build_new_fact(marge.clone(), "Keeps bees.", day()),
        )
        .await
        .expect("the write commits");
    let landed = only(recorder.taken());
    assert_eq!(handles(&landed), vec!["person:marge"]);

    writes
        .update_entity_with_claim(
            &marge,
            build_entity_patch().with_name(Some("Marge S".into())),
            build_new_fact(marge.clone(), "Likes blue.", day()),
        )
        .await
        .expect("the write commits");
    assert_eq!(handles(&only(recorder.taken())), vec!["person:marge"]);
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
    log.inject(Fault::LandedWithNoFence).await;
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

#[derive(Default)]
struct Counted(Mutex<Vec<End>>);

impl Counted {
    fn taken(&self) -> Vec<End> {
        std::mem::take(&mut *self.0.lock().expect("the record"))
    }
}

impl Watch for Counted {
    fn ended(&self, rail: Rail, operation: Operation, end: End, _: std::time::Duration) {
        assert_eq!((rail, operation), (Rail::Memory, Operation::Write));
        self.0.lock().expect("the record").push(end);
    }
}

async fn counted() -> (Writes, Arc<Counted>, InMemoryLog) {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    let _ = seam;
    let counted = Arc::new(Counted::default());
    (
        writes.watched_by(Watched::by(counted.clone())),
        counted,
        log,
    )
}

/// **A call that answers is counted ok, a block included**, as the observed store counts it.
#[tokio::test]
async fn an_answered_call_is_counted_ok_and_a_block_is_an_answer() {
    let (writes, counted, _log) = counted().await;
    add(&writes, "person:marge", "Marge").await;
    writes
        .add_entity(NewEntity::new(
            id("person:homer-simpson"),
            "Homer Simpson",
            "fixture",
        ))
        .await
        .expect("a block is an answer");
    assert_eq!(counted.taken(), vec![End::Ok, End::Ok]);
}

/// **A write that changes nothing leaves its request id free**, so the same id can carry
/// the next write.
#[tokio::test]
async fn a_write_that_changes_nothing_spends_no_request_id() {
    use jojobot_domain::request::{Request, RequestId, Scope, armed, digest_of, within};

    let (writes, _counted, _log) = counted().await;
    let scope = Scope::new(Request {
        bot: id("bot:homer"),
        id: RequestId::parse("nothing-1").expect("a good id"),
        verb: "update_entity".into(),
        digest: digest_of("{}"),
    });
    within(
        scope.clone(),
        armed(writes.decide(
            jojobot_domain::actor::Actor::Bot(id("bot:homer")),
            None,
            |_turn| Ok::<_, MemoryError>(((), "{}".to_string())),
        )),
    )
    .await
    .expect("a write that changes nothing answers");
    assert!(!scope.was_spent(), "nothing was written under the id");
}

/// **A call that is refused is counted as a refusal**, though nothing landed.
#[tokio::test]
async fn a_refused_call_is_counted_as_a_refusal() {
    let (writes, counted, _log) = counted().await;
    let refused = writes
        .archive_entity(&id("person:marge"), "no such thing", None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(counted.taken(), vec![End::Refused]);
}

/// **A call whose outcome is not known is counted as a store error**, as the mail's and the
/// sessions' doors count it: the caller did nothing wrong.
#[tokio::test]
async fn a_call_of_unknown_outcome_is_counted_as_a_store_error() {
    let (writes, counted, log) = counted().await;
    log.inject(Fault::LandedWithNoFence).await;
    let lost = writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert_eq!(counted.taken(), vec![End::StoreError]);
}

/// A port whose append fails as the store does.
struct FailsToAppend(std::sync::Arc<dyn jojobot_domain::log::projection::FamilyPort>);

impl jojobot_domain::log::projection::FamilyLender for FailsToAppend {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(&*self.0, read)
    }
}

#[async_trait]
impl jojobot_domain::log::projection::FamilyPort for FailsToAppend {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.0.settle().await
    }

    async fn submit(
        &self,
        _receipt: Option<(jojobot_domain::request::Reservation, String)>,
        _members: Vec<jojobot_domain::log::projection::Member>,
        _at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        Err(jojobot_domain::log::LogError::Store(
            "the log is down".into(),
        ))
    }
}

/// **A call that fails in the store is counted as a store error**, and the layers that
/// follow a landed write hear nothing of it.
#[tokio::test]
async fn a_call_that_fails_in_the_store_is_counted_as_a_store_error() {
    let (_plain, seam, _log, _) = writes_with_a_bot_and_homer().await;
    let counted = Arc::new(Counted::default());
    let landed = Arc::new(Recorder::default());
    let writes = Writes::over_log(
        Arc::new(FailsToAppend(Arc::new(crate::writer::Writer::holding(
            seam,
        )))),
        jojobot_domain::clock::Clock::Real,
    )
    .watched_by(Watched::by(counted.clone()))
    .watched_by(Watched::by(landed.clone()));

    let failed = writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await;

    assert!(matches!(failed, Err(MemoryError::Store(_))), "{failed:?}");
    assert_eq!(counted.taken(), vec![End::StoreError]);
    assert!(
        landed.taken().is_empty(),
        "nothing landed, so nothing follows"
    );
}
