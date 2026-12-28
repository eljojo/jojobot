//! **Each call is told once to its end, whatever came of it**: an answer, a refusal or a store
//! that failed.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::watch::{End, Operation, Rail, Watch, Watched};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};

use super::logstore_tests::writes_with_a_bot_and_homer;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn add(writes: &Writes, handle: &str, name: &str) {
    writes
        .add_entity(NewEntity::new(id(handle), name, "fixture"))
        .await
        .expect("the thing commits");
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
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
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
    use jojobot_domain::request::{Request, RequestId, Scope, digest_of, within};

    let (writes, _counted, _log) = counted().await;
    let scope = Scope::new(Request {
        bot: id("bot:homer"),
        id: RequestId::parse("nothing-1").expect("a good id"),
        verb: "update_entity".into(),
        digest: digest_of("{}"),
    });
    within(
        scope.clone(),
        writes.decide(
            jojobot_domain::actor::Actor::Bot(id("bot:homer")),
            None,
            |_turn| Ok::<_, MemoryError>(((), "{}".to_string())),
        ),
    )
    .await
    .expect("a write that changes nothing answers");
    assert!(scope.spent().is_none(), "nothing was written under the id");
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
        _members: Vec<jojobot_domain::log::projection::Member>,
        _at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        Err(jojobot_domain::log::LogError::Store(
            "the log is down".into(),
        ))
    }
}

/// **A call that fails in the store is counted as a store error.**
#[tokio::test]
async fn a_call_that_fails_in_the_store_is_counted_as_a_store_error() {
    let (_plain, seam, _log, _) = writes_with_a_bot_and_homer().await;
    let counted = Arc::new(Counted::default());
    let writes = Writes::over_log(
        Arc::new(FailsToAppend(Arc::new(crate::writer::Writer::holding(
            seam,
        )))),
        jojobot_domain::clock::Clock::Real,
    )
    .watched_by(Watched::by(counted.clone()));

    let failed = writes
        .add_entity(NewEntity::new(id("person:marge"), "Marge", "fixture"))
        .await;

    assert!(matches!(failed, Err(MemoryError::Store(_))), "{failed:?}");
    assert_eq!(counted.taken(), vec![End::StoreError]);
}
