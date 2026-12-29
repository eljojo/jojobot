//! What the one owner of the memory promises, over a log that fails on demand.

use std::sync::atomic::{AtomicUsize, Ordering};

use jojobot_domain::log::RunId;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};

use super::*;

/// A log that a start has filled, with no writer on it.
async fn started() -> InMemoryLog {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    harness.log().clone()
}

/// A writer over `log`, on the real clock.
async fn over(log: &InMemoryLog) -> (Writer, Writes) {
    let writer = Writer::open(Arc::new(log.clone()), None)
        .await
        .expect("the log opens");
    let writes = writer.writes(Clock::Real);
    (writer, writes)
}

async fn add(writes: &Writes, handle: &str) -> Result<(), MemoryError> {
    let new = NewEntity::new(EntityId(handle.into()), handle, "fixture");
    let written = writes.add_entity(new).await?.written();
    assert!(written.is_some(), "{handle} is written");
    Ok(())
}

/// Commit one member as a job of its own.
async fn send(writer: &Writer, member: Member) -> Result<(), LogError> {
    send_all(writer, vec![member]).await
}

/// Commit these members as one job.
async fn send_all(writer: &Writer, members: Vec<Member>) -> Result<(), LogError> {
    let sending = writer.clone();
    let work = async move { sending.submit(members, Timestamp::now()).await };
    jojobot_domain::log::command::queued(writer, work).await
}

fn holds(writer: &Writer, handle: &str) -> bool {
    writer.read_claims(|claims| claims.resolve(handle).is_some())
}

/// Whether the writer has said that the server has to end.
fn ended(writer: &Writer) -> bool {
    writer.ended().now_or_never().is_some()
}

async fn batches(log: &InMemoryLog) -> usize {
    let read = log.read_from(Position(0), 1_000).await;
    read.expect("the log reads").len()
}

/// **A write the log says it does not hold changes nothing**, and the server goes on: the same
/// write sent again lands.
#[tokio::test]
async fn a_write_that_did_not_commit_changes_nothing_and_can_be_sent_again() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    add(&writes, "person:homer").await.expect("the first lands");
    let before = writer.now().position;

    log.inject(Fault::BetweenMembers).await;
    let refused = add(&writes, "person:marge").await;
    assert!(matches!(refused, Err(MemoryError::Store(_))), "{refused:?}");
    assert!(!holds(&writer, "person:marge"));
    assert_eq!(writer.now().position, before);
    assert!(!ended(&writer));

    add(&writes, "person:marge").await.expect("sent again");
    assert!(holds(&writer, "person:marge"));
}

/// **A write whose end nobody knows ends the server.** Reads answer from the memory as it was
/// before it, no later write reaches the log, and the next start reads what the log holds.
#[tokio::test]
async fn a_write_whose_end_is_unknown_ends_the_server_and_the_next_start_reads_the_log() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    add(&writes, "person:homer").await.expect("the first lands");

    log.inject(Fault::LandedWithNoFence).await;
    let unknown = add(&writes, "person:marge").await;
    assert!(
        matches!(unknown, Err(MemoryError::Indeterminate)),
        "{unknown:?}"
    );
    assert!(ended(&writer));
    assert!(holds(&writer, "person:homer"));
    assert!(!holds(&writer, "person:marge"));

    let held = batches(&log).await;
    let late = add(&writes, "person:lisa").await;
    assert!(late.is_err(), "{late:?}");
    assert_eq!(batches(&log).await, held);

    let (next, _) = over(&log).await;
    assert!(holds(&next, "person:marge"));
    assert!(!holds(&next, "person:lisa"));
    assert!(!ended(&next));
}

/// **An event of a second writer ends the server**: the memory no longer is what the log holds.
#[tokio::test]
async fn an_event_of_a_second_writer_ends_the_server() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    let (_, others) = over(&log).await;
    let held = batches(&log).await;
    add(&others, "person:marge").await.expect("the other lands");

    let conflict = add(&writes, "person:homer").await;
    assert!(conflict.is_err(), "{conflict:?}");
    assert!(ended(&writer));
    assert!(!holds(&writer, "person:homer"));
    assert_eq!(batches(&log).await, held + 1);
}

/// **What the memory cannot take never reaches the log**: a start would refuse to read it.
#[tokio::test]
async fn an_event_that_the_memory_cannot_take_never_reaches_the_log() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    let change = SessionEvent::SessionChanged {
        run: RunId("nobody".into()),
        change: Change::State {
            state: SessionState::Wrapped,
            by: None,
            displaced_by: None,
        },
        at: Timestamp::now(),
    };
    let event = jojobot_domain::log::Event::new("session_changed", 1, None, change);
    let held = batches(&log).await;
    let answer = send(&writer, Member::Sessions(event)).await;
    assert!(matches!(answer, Err(LogError::Refused(_))), "{answer:?}");
    assert_eq!(batches(&log).await, held);
    add(&writes, "person:homer").await.expect("the next lands");
}

/// **A write that breaks the rules of a handle never reaches the log**: a second live handle for
/// a thing, and the retirement of a spelling the thing does not hold. A start would mend the first
/// with a warning. The same handle again, a numbered alias and a rename are no fault.
#[tokio::test]
async fn a_binding_that_breaks_the_rules_of_a_handle_never_reaches_the_log() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    add(&writes, "person:homer").await.expect("it lands");
    add(&writes, "person:lisa").await.expect("it lands");
    let homer = writer.read_claims(|claims| claims.resolve("person:homer").expect("held").clone());
    let claim =
        |payload| Member::Claims(jojobot_domain::log::Event::new("bound", 1, None, payload));
    let bound = |address: &str| {
        claim(ClaimEvent::AddressBound {
            object: homer.clone(),
            address: address.into(),
        })
    };
    let retired = |address: &str| {
        claim(ClaimEvent::AddressRetired {
            object: homer.clone(),
            address: address.into(),
            day: jiff::civil::date(2026, 11, 5),
        })
    };
    let held = batches(&log).await;
    for (what, broken) in [
        ("a second handle", bound("person:marge")),
        ("a spelling nobody holds", retired("person:marge")),
        ("the spelling of another", retired("person:lisa")),
    ] {
        let answer = send(&writer, broken).await;
        assert!(
            matches!(answer, Err(LogError::Refused(_))),
            "{what}: {answer:?}"
        );
    }
    assert_eq!(batches(&log).await, held);

    for sound in [
        vec![bound("person:homer"), bound("person:homer/1")],
        vec![retired("person:homer"), bound("person:marge")],
    ] {
        send_all(&writer, sound).await.expect("no rule is broken");
    }
    assert!(holds(&writer, "person:marge") && !holds(&writer, "person:homer"));
}

/// **A job that panics fails its own caller and no later one.**
#[tokio::test]
async fn a_job_that_panics_fails_its_own_caller_and_no_later_one() {
    let (writer, writes) = over(&started().await).await;
    let panics = writer.queued(Box::pin(async { panic!("a rule with a fault") }));
    let told = AssertUnwindSafe(panics).catch_unwind().await;
    assert!(told.is_err(), "its caller learns that it did not run");
    add(&writes, "person:homer").await.expect("the next lands");
}

/// **A caller that stops waiting does not stop its write.**
#[tokio::test]
async fn a_write_whose_caller_stopped_waiting_still_lands() {
    let (writer, writes) = over(&started().await).await;
    let mut adding = Box::pin(add(&writes, "person:homer"));
    assert!(futures_util::poll!(&mut adding).is_pending());
    drop(adding);
    writer.drain().await;
    assert!(holds(&writer, "person:homer"));
}

/// Counts what it is told, and panics when told to.
#[derive(Default)]
struct Told {
    times: AtomicUsize,
    panics: bool,
}

impl Subscriber for Told {
    fn applied(&self, members: &[Member]) {
        assert!(!members.is_empty());
        self.times.fetch_add(1, Ordering::SeqCst);
        assert!(!self.panics, "a subscriber with a fault");
    }
}

/// **A subscriber hears of each committed write once, and of no other**, for as long as its owner
/// keeps it. One that panics fails neither the write nor the subscriber after it.
#[tokio::test]
async fn a_subscriber_hears_of_each_committed_write_once() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    let faulty = Arc::new(Told {
        panics: true,
        ..Default::default()
    });
    let told = Arc::new(Told::default());
    writer.subscribe(Arc::downgrade(&(faulty.clone() as Arc<dyn Subscriber>)));
    writer.subscribe(Arc::downgrade(&(told.clone() as Arc<dyn Subscriber>)));

    add(&writes, "person:homer").await.expect("it lands");
    log.inject(Fault::BetweenMembers).await;
    assert!(add(&writes, "person:marge").await.is_err());
    writer.drain().await;
    assert_eq!(told.times.load(Ordering::SeqCst), 1);
    assert_eq!(faulty.times.load(Ordering::SeqCst), 1);

    let kept = Arc::downgrade(&told);
    drop(told);
    assert!(kept.upgrade().is_none(), "the writer keeps no subscriber");
}

/// **A snapshot is taken when the newest one is as many events behind as asked**, and the next
/// start reads the memory from it.
#[tokio::test]
async fn a_snapshot_is_taken_when_it_is_due_and_the_next_start_reads_it() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    add(&writes, "person:homer").await.expect("it lands");
    let head = writer.now().position;

    let covered = writer.covered();
    let behind = head.0 - covered.0;
    writer.keep_snapshot(behind + 1, "").await;
    assert_eq!(writer.covered(), covered, "it is not due");
    writer.keep_snapshot(behind, "").await;
    assert_eq!(writer.covered(), head);

    let (next, _) = over(&log).await;
    assert_eq!(next.covered(), head, "the start read the snapshot");
    assert_eq!(next.now().position, head);
    assert!(holds(&next, "person:homer"));
}

/// **The last job runs after every accepted write, and the queue takes no other.**
#[tokio::test]
async fn the_last_job_runs_after_every_accepted_write_and_no_job_follows_it() {
    let (writer, writes) = over(&started().await).await;
    let mut adding = Box::pin(add(&writes, "person:homer"));
    assert!(futures_util::poll!(&mut adding).is_pending());

    let seen = Arc::new(Mutex::new(None));
    let (put, reads) = (seen.clone(), writer.clone());
    let last = writer.finish(Box::pin(async move {
        *put.lock().unwrap() = Some(holds(&reads, "person:homer"));
    }));
    let late = writer.queued(Box::pin(async {}));
    last.await;
    assert_eq!(*seen.lock().unwrap(), Some(true));
    adding.await.expect("the accepted write is answered");
    let late = AssertUnwindSafe(late).catch_unwind().await;
    assert!(late.is_err(), "a job after the last one does not run");
}

/// Tell the run `ab12` one lesson, as a read does.
async fn teach(writer: &Writer, lesson: &str) -> Result<(), LogError> {
    let told = Member::Teaching(Taught::Recorded {
        run: RunId("ab12".into()),
        domain: lesson.into(),
        taught_at: Timestamp::now(),
    });
    send(writer, told).await
}

fn knows(writer: &Writer, lesson: &str) -> bool {
    writer.now().teaching.told(&RunId("ab12".into()), lesson)
}

/// **A read does not wait until its lesson is saved**: it has its answer while the log still
/// takes the lesson, and the memory knows the lesson then.
#[tokio::test]
async fn a_lesson_is_known_before_the_log_has_taken_it() {
    let log = started().await;
    let (writer, _) = over(&log).await;
    log.inject(Fault::CancelledAcknowledgement).await;
    teach(&writer, "alpha").await.expect("told");
    assert!(knows(&writer, "alpha"));
    log.acknowledgement_pending().await;
}

/// **The log holds the lesson before the next write**, so the next start knows it too.
#[tokio::test]
async fn a_lesson_is_saved_before_the_next_write() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    let held = batches(&log).await;
    teach(&writer, "alpha").await.expect("told");
    add(&writes, "person:homer").await.expect("it lands");
    assert_eq!(batches(&log).await, held + 2);
    let (next, _) = over(&log).await;
    assert!(knows(&next, "alpha"));
    assert!(holds(&next, "person:homer"));
}

/// **A lesson that was not saved stays known until the next start**, and the write after it takes
/// its place in the log.
#[tokio::test]
async fn a_lesson_that_was_not_saved_is_known_until_the_next_start() {
    let log = started().await;
    let (writer, writes) = over(&log).await;
    let held = batches(&log).await;
    log.inject(Fault::BetweenMembers).await;
    teach(&writer, "alpha").await.expect("told");
    writer.drain().await;
    assert!(knows(&writer, "alpha"));
    assert_eq!(batches(&log).await, held);
    assert!(!ended(&writer));

    add(&writes, "person:homer").await.expect("it lands");
    let (next, _) = over(&log).await;
    assert!(!knows(&next, "alpha"));
    assert!(holds(&next, "person:homer"));
}
