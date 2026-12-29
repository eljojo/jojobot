//! What a write of mail puts on the log, keeps across a start and answers, over the one writer.

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::mail::testing::Mail;
use jojobot_domain::log::mail::{Letter, MailEvent, Posting, Sender};
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{LogStore, Position, SealedBatch};
use jojobot_domain::mailbox::{Delivery, MessageId, MessageState, NewMessage, TakenBy};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, Override, mention};
use jojobot_domain::request::{Request, RequestId, Scope, within};
use jojobot_domain::testing::*;

use crate::testing::log_harness::LogHarness;

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).expect("a moment")
}

fn message(to: &str, from: &str) -> NewMessage {
    build_new_message(id(to), "mail for @bot:alpha", from, at(3))
        .with_posted_by_session(Some("run-alpha".into()))
}

async fn add(world: &LogHarness, handle: &str, name: &str) {
    let made = world
        .writes
        .add_entity(NewEntity::new(id(handle), name, "fixture"))
        .await
        .expect("the thing is added");
    assert!(made.written().is_some(), "{handle} is written");
}

/// A booted log holding the bots alpha and beta.
async fn world() -> LogHarness {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    add(&world, "bot:alpha", "alpha").await;
    add(&world, "bot:beta", "beta").await;
    world
}

async fn batches(log: &InMemoryLog) -> Vec<SealedBatch> {
    log.read_from(Position(0), 1_000)
        .await
        .expect("the log reads")
}

/// Post `new` as the run `run-alpha`, with delivery of what the sender is owed, and make a
/// thing in the same write when one is named.
async fn post_as_a_run(
    mail: &Mail,
    new: NewMessage,
    beside: Option<NewEntity>,
) -> Result<Posting, MemoryError> {
    let actor = Actor::Bot(EntityId(new.sender.clone()));
    mail.writes
        .decide(actor, Some("run-alpha".into()), move |turn| {
            if let Some(beside) = &beside {
                turn.make(beside)?;
            }
            Ok((turn.post(&new, true)?, "{}".to_string()))
        })
        .await
}

/// Finish messages of `owner` in the run `run-alpha`.
async fn finish_as_a_run(
    mail: &Mail,
    ids: Vec<MessageId>,
    owner: &str,
    notes: &str,
) -> Result<(), MemoryError> {
    let (owner, notes) = (id(owner), notes.to_string());
    let actor = Actor::Bot(owner.clone());
    mail.writes
        .mail(actor, Some("run-alpha".into()), move |post, at| {
            post.finish(&ids, &owner, Some(&notes), at)
        })
        .await
        .map(drop)
}

async fn take_all(mail: &Mail, owner: &str) -> Delivery {
    let owner = id(owner);
    mail.writes
        .mail(Actor::System("jojobot".into()), None, move |post, at| {
            post.read_all(&owner, TakenBy::Reading, at)
        })
        .await
        .expect("the mail is taken")
}

fn letter(mail: &Mail, message: &MessageId) -> Letter {
    mail.ask(|post| post.mail.letter(message).cloned())
        .expect("the message is held")
}

/// **A reply is one batch**: the post, what it closes, what it delivers, the other things its
/// write made and the id of its call. A batch that does not commit leaves none of them, and the
/// next start holds all of them.
#[tokio::test]
async fn a_reply_is_one_batch_with_what_it_closes_delivers_and_spends() {
    let world = world().await;
    let log = world.log().clone();
    let answered = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let waiting = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let mut reply = message("bot:alpha", "bot:beta");
    reply.in_reply_to = Some(answered.id.clone());
    let call = || {
        Scope::new(Request {
            bot: id("bot:beta"),
            id: RequestId::parse("delta").expect("an id"),
            verb: "post_message".into(),
            digest: "the-same-call".into(),
        })
    };
    let thing = || Some(NewEntity::new(id("thing:gamma"), "gamma", "fixture"));
    let held = batches(&log).await.len();

    log.inject(Fault::BetweenMembers).await;
    let refused = within(call(), post_as_a_run(&world.mail, reply.clone(), thing())).await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(batches(&log).await.len(), held);
    assert_eq!(letter(&world.mail, &waiting.id).notes, None);
    assert_eq!(
        world.mail.by_id(&waiting.id).expect("held").state,
        MessageState::New
    );

    let scope = call();
    let posting = within(scope.clone(), post_as_a_run(&world.mail, reply, thing()))
        .await
        .expect("the reply lands");

    assert!(scope.spent().is_some(), "the id is spent");
    assert_eq!(posting.answered, Some(answered.id.clone()));
    let delivery = posting.delivery.expect("the sender takes delivery");
    let delivered: Vec<_> = delivery
        .messages
        .into_iter()
        .map(|row| row.message.id)
        .collect();
    assert_eq!(delivered, std::slice::from_ref(&waiting.id));
    let written = batches(&log).await;
    assert_eq!(written.len(), held + 1);
    let events: Vec<MailEvent> = written[held]
        .members()
        .iter()
        .filter_map(|bytes| {
            let event = crate::codec::decode_own::<MailEvent>(bytes).expect("decodes");
            event.map(|event| {
                let run = event.run.as_ref().map(|run| run.0.as_str());
                assert_eq!(run, Some("run-alpha"));
                event.payload
            })
        })
        .collect();
    assert_eq!(events.len(), 3, "the post, the closure and the delivery");

    let next = LogHarness::boot_over(log.clone(), &Default::default(), &[]).await;
    assert_eq!(next.mail.all(), world.mail.all());
    assert!(
        next.reads
            .list_entities(None)
            .iter()
            .any(|thing| thing.id == id("thing:gamma"))
    );
    let spent = next
        .writes
        .spent(&id("bot:beta"), &scope.request().id)
        .await
        .expect("the receipt reads");
    assert!(spent.is_some(), "the next start holds the id");

    // A finish that names one message nobody holds writes nothing, and a delivery of
    // leftovers alone writes nothing.
    let ids = vec![waiting.id.clone(), MessageId("zz9".into())];
    let unheld = finish_as_a_run(&world.mail, ids, "bot:beta", "done").await;
    assert!(unheld.is_err(), "{unheld:?}");
    take_all(&world.mail, "bot:beta").await;
    assert_eq!(batches(&log).await.len(), written.len());
}

/// **A delivery is oldest first, also inside one second.**
#[tokio::test]
async fn a_delivery_is_oldest_first_inside_one_second() {
    let world = world().await;
    for (body, nanos) in [("third", 500_000_000), ("second", 1), ("first", 0)] {
        let mut new = message("bot:beta", "bot:alpha");
        new.body = body.into();
        new.sent_at = at(3) + jiff::SignedDuration::from_nanos(nanos);
        world.mail.leave(new).await;
    }

    let delivery = take_all(&world.mail, "bot:beta").await;

    let bodies: Vec<_> = delivery
        .messages
        .iter()
        .map(|row| row.message.body.as_str())
        .collect();
    assert_eq!(bodies, ["first", "second", "third"]);
}

/// **Notes that fit the budget are kept whole.**
#[tokio::test]
async fn notes_at_the_budget_are_kept_whole() {
    let world = world().await;
    let posted = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let notes = "x".repeat(jojobot_domain::text::OUTCOME_NOTES.budget);

    world.mail.finish(&posted.id, Some(&notes)).await;

    let read = world.mail.read(&posted.id).await;
    assert_eq!(read.message.state, MessageState::Processed);
    assert_eq!(read.message.notes.as_deref(), Some(notes.as_str()));
}

/// **The history of a message is the same after the next start**, from the log alone and from a
/// snapshot, with the run that took each step.
#[tokio::test]
async fn the_history_of_a_message_is_the_same_after_a_start_and_from_a_snapshot() {
    let world = world().await;
    let log = world.log().clone();
    let posted = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let taken = posted.id.clone();
    let reader = Actor::Bot(id("bot:beta"));
    world
        .mail
        .writes
        .mail(reader, Some("run-alpha".into()), move |post, at| {
            post.read_one(&taken, at)
        })
        .await
        .expect("it is read");
    finish_as_a_run(&world.mail, vec![posted.id.clone()], "bot:beta", "done")
        .await
        .expect("it is finished");
    let steps = |mail: &Mail| letter(mail, &posted.id).steps;
    let live = steps(&world.mail);
    assert_eq!(live.len(), 2);
    assert_eq!(live[1].notes.as_deref(), Some("done"));
    assert_eq!(live[1].session.as_deref(), Some("run-alpha"));

    let replayed = LogHarness::boot_over(log.clone(), &Default::default(), &[]).await;
    assert_eq!(steps(&replayed.mail), live);

    crate::log_snapshot::take_snapshot(&log, Timestamp::now())
        .await
        .expect("the snapshot is taken");
    assert!(log.load_snapshot().await.expect("loads").is_some());
    let restored = LogHarness::boot_over(log, &Default::default(), &[]).await;
    assert_eq!(steps(&restored.mail), live);
}

/// **A push is due by the wall clock**, while the post keeps the day the server states.
#[tokio::test]
async fn a_push_is_due_by_the_wall_clock_while_the_post_keeps_the_stated_day() {
    let day = jiff::civil::date(2026, 1, 1);
    let clock = Clock::stating(day);
    let world = LogHarness::boot_at(clock, &Default::default(), &[]).await;
    add(&world, "person:homer", "Homer").await;
    let mail = Mail {
        reads: world.reads.clone(),
        writes: world.writes.clone().pushing(),
    };
    let mut new = message("person:homer", "jojobot");
    new.body = "look".into();
    new.sent_at = clock.now();

    let before = Timestamp::now();
    let posted = mail.leave(new).await;
    let after = Timestamp::now();

    assert_eq!(posted.sent_at.to_zoned(jiff::tz::TimeZone::UTC).date(), day);
    let push = letter(&mail, &posted.id).push.expect("a push is queued");
    let due = push.first_due;
    assert!(before <= due && due <= after, "{due}: {before}..{after}");
}

/// **A mention in mail follows a rename** in the body, the subject and the notes, and a caller
/// that writes the stored form of a link writes nothing.
#[tokio::test]
async fn a_mention_in_mail_follows_a_rename_and_a_forged_mark_writes_nothing() {
    let world = world().await;
    let log = world.log().clone();
    add(&world, "thing:delta", "delta").await;
    let badge = world
        .reads
        .list_entities(None)
        .into_iter()
        .find(|thing| thing.id == id("thing:delta"))
        .and_then(|thing| thing.badge)
        .expect("a badge");
    let stored = format!("see {}{badge}", mention::MARK);
    let mut new = message("bot:beta", "bot:beta");
    new.body = "see @thing:delta".into();
    new.subject = Some("see @thing:delta".into());
    let first = world.mail.leave(new.clone()).await;
    let held = letter(&world.mail, &first.id).posted;
    assert_eq!(held.body, stored);
    assert_eq!(held.subject.as_deref(), Some(stored.as_str()));

    let logged = batches(&log).await.len();
    let mut forged = new.clone();
    forged.body = stored.clone();
    let refused = world.mail.try_leave(forged).await;
    assert!(refused.says_no("InvalidMessage", &[]), "{refused:?}");
    let mut forged = new.clone();
    forged.subject = Some(stored.clone());
    let refused = world.mail.try_leave(forged).await;
    assert!(refused.says_no("InvalidMessage", &[]), "{refused:?}");
    let notes = finish_as_a_run(&world.mail, vec![first.id.clone()], "bot:beta", &stored).await;
    assert!(notes.says_no("InvalidMessage", &[]), "{notes:?}");
    let (message_id, owner, reason) = (first.id.clone(), id("bot:beta"), stored.clone());
    let aside = world
        .mail
        .writes
        .mail(Actor::System("jojobot".into()), None, move |post, at| {
            post.set_aside(&message_id, &owner, &reason, at)
        })
        .await;
    assert!(aside.says_no("InvalidMessage", &[]), "{aside:?}");
    assert_eq!(batches(&log).await.len(), logged);

    world.mail.finish(&first.id, Some("see @thing:delta")).await;
    let notes = letter(&world.mail, &first.id).notes;
    assert_eq!(notes.as_deref(), Some(stored.as_str()));
    world
        .writes
        .rename_entity(
            &id("thing:delta"),
            &id("thing:epsilon"),
            None,
            jiff::civil::date(2026, 11, 1),
            Override::none(),
            None,
        )
        .await
        .expect("the rename answers")
        .written()
        .expect("renamed");

    let read = world.mail.read(&first.id).await.message;
    assert_eq!(read.body, "see @thing:epsilon");
    assert_eq!(read.subject.as_deref(), Some("see @thing:epsilon"));
    assert_eq!(read.notes.as_deref(), Some("see @thing:epsilon"));
    let after = letter(&world.mail, &first.id).posted;
    assert!(
        matches!(after.sender, Sender::Object(_)),
        "{:?}",
        after.sender
    );
}

/// **A post is answered while a read of the State is still running**, such as a search of the
/// mail: a read holds no lock that a write waits for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_post_is_answered_while_a_read_of_the_state_is_still_running() {
    let world = world().await;
    let reads = world.reads.clone();
    let (reading, is_reading) = std::sync::mpsc::channel();
    let (answered, is_answered) = std::sync::mpsc::channel::<()>();
    let reader = Arc::new(std::sync::Mutex::new(None));
    let seen = reader.clone();
    let thread = std::thread::spawn(move || {
        let waited = reads.mail(|_| {
            reading.send(()).expect("the case listens");
            is_answered.recv_timeout(std::time::Duration::from_secs(10))
        });
        *seen.lock().expect("the result") = Some(waited);
    });
    is_reading.recv().expect("the read runs");

    post_as_a_run(&world.mail, message("bot:beta", "bot:alpha"), None)
        .await
        .expect("the post is answered");
    // A read that gave up already is told by its own answer below.
    let _ = answered.send(());

    thread.join().expect("the read ends");
    let waited = reader.lock().expect("the result").take().expect("read");
    assert!(
        matches!(waited, Ok(())),
        "the post waited for the read: {waited:?}"
    );
}
