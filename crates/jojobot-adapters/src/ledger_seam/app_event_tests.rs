//! **An app's event through `Writes` over the seam's port.** The attempt is decided from
//! the ledger before anything is written; a new attempt writes the event, its first
//! claim and the spent attempt as one append; a repeat of it answers the receipt and a
//! different body under the same attempt is a conflict. Nothing here touches a store.

use jojobot_domain::app::{AppEvent, AppOutcome};
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::{EntityId, Guarded, MemoryError, NewEntity, NewFact};

use super::logstore_tests::writes_with_a_bot_and_homer;

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 1)
}

async fn batches(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// An app write of the event `handle`, under `attempt`, with the body `digest`.
fn an_event(handle: &str, name: &str, attempt: &str, digest: &str) -> AppEvent {
    let id = EntityId(handle.into());
    AppEvent {
        entity: NewEntity::new(id.clone(), name, "fixture"),
        first: NewFact::about(id, "The app saw it.", day()),
        app: "alpha".into(),
        attempt: attempt.into(),
        digest: digest.into(),
    }
}

/// **A new attempt writes the event, its first claim and the spent attempt as one
/// append.**
#[tokio::test]
async fn a_new_attempt_lands_the_event_and_its_claim_as_one_append() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    let before = batches(&log).await;

    let outcome = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await
        .expect("the attempt answers");

    let AppOutcome::Landed(landed) = outcome else {
        panic!("a new attempt lands: {outcome:?}");
    };
    let Guarded::Written((entity, fact)) = *landed else {
        panic!("the guard lets it through");
    };
    assert_eq!(entity.id, EntityId("event:alpha".into()));
    assert_eq!(fact.content, "The app saw it.");
    assert_eq!(batches(&log).await, before + 1, "one append");
}

/// **The same attempt with the same body answers the receipt and writes nothing.**
#[tokio::test]
async fn a_repeat_answers_the_receipt_and_writes_nothing() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    let first = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await
        .expect("the attempt answers")
        .landed()
        .expect("it landed");
    let before = batches(&log).await;

    let again = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await
        .expect("the repeat answers");

    let AppOutcome::Repeat(receipt) = again else {
        panic!("the attempt had landed: {again:?}");
    };
    assert_eq!(receipt.handle, first.0.id.to_string());
    assert_eq!(receipt.address, first.1.address().to_string());
    assert_eq!(batches(&log).await, before, "a repeat appends nothing");
}

/// **The same attempt with another body is a conflict and writes nothing.**
#[tokio::test]
async fn another_body_under_a_spent_attempt_is_a_conflict() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await
        .expect("the attempt answers");
    let before = batches(&log).await;

    let other = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-b"))
        .await
        .expect("the attempt answers");

    assert!(matches!(other, AppOutcome::Conflict), "{other:?}");
    assert_eq!(batches(&log).await, before);
}

/// **A name the guard blocks writes nothing and leaves the attempt unspent**, so the
/// same attempt with a name that passes still lands.
#[tokio::test]
async fn a_blocked_event_leaves_the_attempt_unspent() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    writes
        .add_entity(NewEntity::new(
            EntityId("event:omega".into()),
            "Homer Simpson",
            "fixture",
        ))
        .await
        .expect("the first thing commits");
    let before = batches(&log).await;

    let blocked = writes
        .record_app_event(an_event("event:alpha", "Homer", "one", "digest-a"))
        .await
        .expect("a block is an answer");
    let AppOutcome::Landed(landed) = blocked else {
        panic!("{blocked:?}");
    };
    assert!(matches!(*landed, Guarded::Blocked { .. }), "{landed:?}");
    assert_eq!(batches(&log).await, before, "a block appends nothing");

    let passed = writes
        .record_app_event(an_event("event:beta", "Krusty", "one", "digest-a"))
        .await
        .expect("the attempt answers");
    assert!(
        matches!(passed, AppOutcome::Landed(ref landed) if matches!(**landed, Guarded::Written(_))),
        "{passed:?}"
    );
}

/// **A write whose acknowledgement was lost leaves the attempt unspent for that call, and
/// the resend settles from the log and finds it spent**: it answers the receipt.
#[tokio::test]
async fn a_lost_acknowledgement_is_answered_as_a_repeat_on_the_resend() {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    log.inject(Fault::LostAcknowledgement).await;

    let lost = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(
        !seam.behind(),
        "the seam recovered the lost acknowledgement before it answered"
    );
    let before = batches(&log).await;

    let resent = writes
        .record_app_event(an_event("event:alpha", "Homer's show", "one", "digest-a"))
        .await
        .expect("the resend answers");

    assert!(matches!(resent, AppOutcome::Repeat(_)), "{resent:?}");
    assert_eq!(batches(&log).await, before, "the resend appends nothing");
}

/// A port whose commit is beaten: just before it submits, another writer commits through a
/// second seam over the same log, so the log has moved under the write when it appends.
struct Beaten {
    own: crate::ledger_seam::SeamPort,
    foreign:
        std::sync::Mutex<Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>>>,
}

impl jojobot_domain::log::claims::ClaimsLender for Beaten {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(&self.own, read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for Beaten {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(&self.own, read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for Beaten {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.own.settle().await
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        let foreign = self.foreign.lock().expect("the foreign write").take();
        if let Some(foreign) = foreign {
            foreign.await;
        }
        self.own.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.own.app_attempt(key)
    }
}

/// Two seams over one log, and a handle whose commit is beaten by `foreign`, which is
/// given the writes of the second seam.
async fn two_writers(
    foreign: impl FnOnce(
        jojobot_domain::log::claims::Writes,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
) -> (
    jojobot_domain::log::claims::Writes,
    InMemoryLog,
    std::sync::Arc<super::Seam>,
) {
    use jojobot_domain::clock::Clock;
    use jojobot_domain::log::claims::Writes;

    let log = InMemoryLog::default();
    let own = super::logstore_tests::booted(&log).await;
    let other = super::Seam::over(std::sync::Arc::new(log.clone()))
        .await
        .expect("the second seam opens");
    let rival = Writes::over_log(
        std::sync::Arc::new(crate::ledger_seam::SeamPort(other)),
        Clock::Real,
    );
    let port = std::sync::Arc::new(Beaten {
        own: crate::ledger_seam::SeamPort(own.clone()),
        foreign: std::sync::Mutex::new(Some(foreign(rival))),
    });
    (Writes::over_log(port, Clock::Real), log, own)
}

/// **A write the log moved under is decided again, and a rival that spent the same
/// attempt first is answered as a repeat.** The first call decides the attempt unspent,
/// the rival commits the same attempt, the first call's append is a conflict, and the
/// second pass settles, finds the attempt spent and answers the winner's receipt. The log
/// holds the event once.
#[tokio::test]
async fn a_rival_that_spent_the_same_attempt_is_answered_as_a_repeat() {
    let (writes, log, seam) = two_writers(|rival| {
        Box::pin(async move {
            rival
                .record_app_event(an_event("event:alpha", "Alpha show", "one", "digest-a"))
                .await
                .expect("the rival lands");
        })
    })
    .await;
    let before = batches(&log).await;

    let outcome = writes
        .record_app_event(an_event("event:alpha", "Alpha show", "one", "digest-a"))
        .await
        .expect("the attempt answers");

    let AppOutcome::Repeat(receipt) = outcome else {
        panic!("the rival's attempt is answered as a repeat: {outcome:?}");
    };
    assert_eq!(receipt.handle, "event:alpha");
    assert_eq!(
        batches(&log).await,
        before + 1,
        "the event was written once"
    );
    let held = seam.read_claims(|state| {
        state
            .listing()
            .iter()
            .filter(|row| row.id == EntityId("event:alpha".into()))
            .count()
    });
    assert_eq!(held, 1, "the log holds the event once");
}

/// **A write the log moved under by another write lands on the next pass.**
#[tokio::test]
async fn a_rival_write_of_something_else_leaves_the_call_to_land_on_the_next_pass() {
    let (writes, log, _seam) = two_writers(|rival| {
        Box::pin(async move {
            rival
                .add_entity(NewEntity::new(
                    EntityId("event:beta".into()),
                    "Beta show",
                    "fixture",
                ))
                .await
                .expect("the rival lands");
        })
    })
    .await;
    let before = batches(&log).await;

    let outcome = writes
        .record_app_event(an_event("event:alpha", "Alpha show", "one", "digest-a"))
        .await
        .expect("the attempt answers");

    assert!(
        matches!(outcome, AppOutcome::Landed(ref landed) if matches!(**landed, Guarded::Written(_))),
        "{outcome:?}"
    );
    assert_eq!(
        batches(&log).await,
        before + 2,
        "the rival's write and the event, once each"
    );
}
