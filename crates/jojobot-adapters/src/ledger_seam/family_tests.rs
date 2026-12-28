//! Mixed-family batches share admission, append, recovery and replay.

use jojobot_domain::testing::*;
use std::sync::{Arc, Mutex};

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::mail::testing::Mail;
use jojobot_domain::log::mail::{MailEvent, Posted, Sender};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{Event, LogStore, Position};
use jojobot_domain::mailbox::{MailboxError, Message, MessageId, MessageState};
use jojobot_domain::memory::{EntityId, NewEntity};

use super::Seam;
use super::fixtures::{actor, at, claims_events, homer, request_id, spent};
use super::logstore_tests::booted;
use crate::ledger_log::LedgerError;
use crate::replica::StoredBatch;
use crate::testing::log_harness::LogHarness;
use crate::writer::publish::{Change, Subscriber};

fn mail() -> Vec<Member> {
    [
        MailEvent::MailboxCreated {
            box_id: "alpha".into(),
            owner: homer(),
        },
        MailEvent::MailImportCompleted,
    ]
    .into_iter()
    .map(|payload| {
        Member::Mail(Event {
            event_kind: String::new(),
            meaning_version: 0,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            occurred_at: None,
            written_at: Some(at(1)),
            imported_source_time: None,
            payload,
        })
    })
    .collect()
}

/// A post that can be applied once: a State that holds the message refuses it again.
fn posted_to_homer() -> Member {
    Member::Mail(Event {
        event_kind: String::new(),
        meaning_version: 0,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        occurred_at: None,
        written_at: Some(at(1)),
        imported_source_time: None,
        payload: MailEvent::MessagePosted(Box::new(Posted {
            message: MessageId("alpha".into()),
            sender: Sender::Jojobot,
            recipient: homer(),
            subject: None,
            body: "a body".into(),
            in_reply_to: None,
            thread_root: MessageId("alpha".into()),
            supersedes: None,
            sent_at: at(1),
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        })),
    })
}

fn assert_applied(seam: &Seam) {
    assert!(seam.answers_now(), "a filled State says it can answer");
    assert!(seam.read(|state| state.lookup(&actor(), &request_id(), at(1)).is_some()));
    assert!(seam.lend_families(&mut |state| {
        assert_eq!(state.claims.resolve("person:homer"), Some(&homer()));
        assert!(state.mail.import_completed());
    }));
}

#[tokio::test]
async fn mail_and_claims_and_the_receipt_commit_as_one_batch_and_replay() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit_members(
        [Seam::members(vec![spent()], claims_events()), mail()].concat(),
        at(1),
    )
    .await
    .unwrap();
    assert_applied(&seam);
    let batches = log.read_from(Position(0), 16).await.unwrap();
    assert_eq!(batches.len(), 2, "the import and one mixed write");
    assert_eq!(batches[1].members().len(), 5);
    let replayed = Seam::over(Arc::new(log)).await.unwrap();
    assert_applied(&replayed);
}

#[tokio::test]
async fn a_mail_batch_that_does_not_commit_moves_no_family() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    log.inject(Fault::BetweenMembers).await;
    assert!(
        seam.submit_members(
            [Seam::members(vec![spent()], claims_events()), mail()].concat(),
            at(1)
        )
        .await
        .is_err()
    );
    assert!(seam.read(|state| state.lookup(&actor(), &request_id(), at(1)).is_none()));
    assert!(seam.lend_families(&mut |state| {
        assert!(state.claims.resolve("person:homer").is_none());
        assert!(state.mail.all().is_empty());
        assert!(!state.mail.import_completed());
    }));
    assert_eq!(log.read_from(Position(0), 16).await.unwrap().len(), 1);
}

struct AppliedSubscriber {
    seam: Arc<Seam>,
    ranges: Mutex<Vec<jojobot_domain::log::Range>>,
}

#[async_trait::async_trait]
impl Subscriber for AppliedSubscriber {
    async fn changed(&self, changes: &[Change]) {
        for change in changes {
            if let Change::Appended(batch) = change {
                assert_applied(&self.seam);
                self.ranges.lock().unwrap().push(batch.range);
            }
        }
    }
}

#[tokio::test]
async fn a_mail_range_is_published_once_after_all_families_apply() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let writer = crate::writer::Writer::default();
    let subscriber = Arc::new(AppliedSubscriber {
        seam: seam.clone(),
        ranges: Mutex::new(Vec::new()),
    });
    let subscribed: Arc<dyn Subscriber> = subscriber.clone();
    writer.subscribe_borrowed(Arc::downgrade(&subscribed));
    writer
        .run(async move {
            seam.submit_members(
                [Seam::members(vec![spent()], claims_events()), mail()].concat(),
                at(1),
            )
            .await
            .unwrap();
        })
        .await;
    let batches = log.read_from(Position(0), 16).await.unwrap();
    assert_eq!(*subscriber.ranges.lock().unwrap(), vec![batches[1].range()]);
}

fn message(to: &str, from: &str) -> jojobot_domain::mailbox::NewMessage {
    build_new_message(EntityId(to.into()), "mail for @bot:alpha", from, at(3))
        .with_posted_by_session(Some("run-alpha".into()))
}

/// A world that holds the bots alpha and beta.
async fn mail_world() -> LogHarness {
    let world = LogHarness::boot(&Default::default(), &[]).await;
    for (handle, name) in [("bot:alpha", "Alpha"), ("bot:beta", "Beta")] {
        world
            .writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    world
}

/// Post as the run `run-alpha`, with delivery of what the sender is owed.
async fn post_as_a_run(
    mail: &Mail,
    new: jojobot_domain::mailbox::NewMessage,
) -> Result<jojobot_domain::log::mail::Posting, MailboxError> {
    let actor = Actor::Bot(EntityId(new.sender.clone()));
    mail.writes
        .decide(actor, Some("run-alpha".into()), move |turn| {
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
) -> Result<(), MailboxError> {
    let (owner, notes) = (EntityId(owner.into()), notes.to_string());
    let actor = Actor::Bot(owner.clone());
    mail.writes
        .mail(actor, Some("run-alpha".into()), move |post, at| {
            post.finish(&ids, &owner, Some(&notes), at)
        })
        .await
        .map(drop)
}

async fn read_all_of(mail: &Mail, owner: &str) -> jojobot_domain::mailbox::Delivery {
    let owner = EntityId(owner.into());
    mail.writes
        .mail(Actor::System("jojobot".into()), None, move |post, at| {
            post.read_all(&owner, jojobot_domain::mailbox::TakenBy::Reading, at)
        })
        .await
        .expect("the mail is taken")
}

/// The mail a seam holds, read and written through it.
fn mail_over(seam: Arc<Seam>) -> Mail {
    let port = Arc::new(crate::writer::Writer::holding(seam));
    Mail {
        reads: Reads::new(port.clone(), Arc::new(|| Ok(()))),
        writes: Writes::over_log(port, jojobot_domain::clock::Clock::Real),
    }
}

#[tokio::test]
async fn restored_mail_a_crlf_body_normalizes_to_plain_newlines() {
    let world = mail_world().await;
    let mut input = message("bot:beta", "bot:alpha");
    input.body =
        "first\r\r\n\r\ncompare a & b, 1 < 2 > 0, keep &amp;\r\n\r\n```\na loose fence".into();
    input.subject = Some("<alpha> & beta | *gamma*".into());
    let expected = "first\n\ncompare a & b, 1 < 2 > 0, keep &amp;\n\n```\na loose fence";
    let posted = world.mail.leave(input).await;
    assert_eq!(posted.body, expected);
    assert_eq!(posted.subject.as_deref(), Some("<alpha> & beta | *gamma*"));
    let delivered = world.mail.read(&posted.id).await;
    assert_eq!(delivered.message.body, expected);
    assert_eq!(delivered.message.subject, posted.subject);
}

#[tokio::test]
async fn restored_mail_a_delivery_orders_inside_one_second() {
    let world = mail_world().await;
    for (body, nanos) in [("third", 500_000_000), ("second", 1), ("first", 0)] {
        let mut input = message("bot:beta", "bot:alpha");
        input.body = body.into();
        input.sent_at = at(3) + jiff::SignedDuration::from_nanos(nanos);
        world.mail.leave(input).await;
    }
    let delivery = read_all_of(&world.mail, "bot:beta").await;
    assert_eq!(
        delivery
            .messages
            .iter()
            .map(|row| row.message.body.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert_eq!(
        delivery
            .messages
            .iter()
            .map(|row| row.message.sent_at)
            .collect::<Vec<_>>(),
        [
            at(3),
            at(3) + jiff::SignedDuration::from_nanos(1),
            at(3) + jiff::SignedDuration::from_nanos(500_000_000)
        ]
    );
}

#[tokio::test]
async fn restored_mail_notes_that_fit_are_untouched() {
    let world = mail_world().await;
    let posted = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let notes = "x".repeat(jojobot_domain::mailbox::NOTES_BUDGET);
    world.mail.finish(&posted.id, Some(&notes)).await;
    let read = world.mail.read(&posted.id).await;
    assert_eq!(read.message.state, MessageState::Processed);
    assert_eq!(read.message.notes.as_deref(), Some(notes.as_str()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restored_mail_simultaneous_replacements_of_one_message_land_exactly_one() {
    use jojobot_domain::mailbox::SupersedeRefusal;

    let world = mail_world().await;
    let original = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let ready = Arc::new(tokio::sync::Barrier::new(4));
    let mut calls = tokio::task::JoinSet::new();
    for number in 0..4 {
        let handle = world.mail.clone();
        let ready = ready.clone();
        let mut input = message("bot:beta", "bot:alpha");
        input.body = format!("replacement {number}");
        input.supersedes = Some(original.id.clone());
        calls.spawn(async move {
            ready.wait().await;
            handle.try_leave(input).await.map(|posting| posting.posted)
        });
    }
    let mut answers = Vec::new();
    while let Some(answer) = calls.join_next().await {
        answers.push(answer.unwrap());
    }
    let written: Vec<&Message> = answers.iter().filter_map(|a| a.as_ref().ok()).collect();
    assert_eq!(written.len(), 1, "{answers:?}");
    for answer in &answers {
        match answer {
            Ok(_) => {}
            Err(MailboxError::CannotSupersede(SupersedeRefusal::AlreadySuperseded {
                by, ..
            })) => {
                assert_eq!(by, written[0].id.as_str());
            }
            other => panic!("unexpected replacement result: {other:?}"),
        }
    }
    let counted = world.mail.counts("bot:beta");
    assert_eq!((counted.total(), counted.superseded), (2, 1));
    let stored = world.mail.all();
    assert_eq!(stored.len(), 2);
    assert_eq!(
        stored
            .iter()
            .find(|row| row.id == original.id)
            .unwrap()
            .superseded_by
            .as_ref(),
        Some(&written[0].id)
    );
}

#[tokio::test]
async fn a_post_commits_its_closure_delivery_and_request_as_one_batch() {
    use jojobot_domain::request::{self, Request, Scope};
    let world = mail_world().await;
    let (seam, log) = (world.seam(), world.log().clone());
    let answered = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let waiting = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let before = log.read_from(Position(0), 64).await.unwrap();
    let mut reply = message("bot:alpha", "bot:beta");
    reply.in_reply_to = Some(answered.id.clone());
    let scope = Scope::new(Request {
        bot: EntityId("bot:beta".into()),
        id: request::RequestId::parse("alpha-mail").unwrap(),
        verb: "post_message".into(),
        digest: "alpha".into(),
    });
    let posting = request::within(scope.clone(), post_as_a_run(&world.mail, reply))
        .await
        .unwrap();
    assert_eq!(posting.answered, Some(answered.id.clone()));
    let delivered: Vec<_> = posting
        .delivery
        .expect("the sender takes delivery")
        .messages
        .into_iter()
        .map(|row| row.message.id)
        .collect();
    assert_eq!(delivered, std::slice::from_ref(&waiting.id));
    assert_eq!(posting.posted.sender_mail_waiting_at_send, Some(2));
    assert_eq!(posting.posted.body, "mail for @bot:alpha");
    let batches = log.read_from(Position(0), 64).await.unwrap();
    assert_eq!(batches.len(), before.len() + 1);
    let batch = batches.last().unwrap();
    assert_eq!(
        batch.members().len(),
        4,
        "post, closure, delivery and request"
    );
    let events: Vec<_> = batch
        .members()
        .iter()
        .filter_map(|bytes| crate::family_codec::decode_own::<MailEvent>(bytes).unwrap())
        .collect();
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|event| event.run.as_ref().map(|run| run.0.as_str()) == Some("run-alpha"))
    );
    let MailEvent::MessagePosted(stored) = &events[0].payload else {
        panic!("the post is first");
    };
    let (alpha, beta) = seam.read_claims(|state| {
        (
            state.resolve("bot:alpha").unwrap().clone(),
            state.resolve("bot:beta").unwrap().clone(),
        )
    });
    assert_eq!(stored.body, format!("mail for @#{}", alpha.0));
    assert!(!stored.body.contains("@bot:alpha"));
    assert!(seam.read(|ledger| {
        ledger
            .lookup(
                &beta,
                &jojobot_domain::log::RequestId("alpha-mail".into()),
                jiff::Timestamp::now(),
            )
            .is_some()
    }));
    let replayed = mail_over(Seam::over(Arc::new(log.clone())).await.unwrap());
    assert_eq!(world.mail.all(), replayed.all());
    let history = replayed.ask(|post| post.history(post.mail.letter(&answered.id).unwrap()));
    assert_eq!(
        history.last().unwrap().by_session.as_deref(),
        Some("run-alpha")
    );
    let checkpoint = batches.len();
    assert!(
        finish_as_a_run(
            &world.mail,
            vec![waiting.id.clone(), MessageId("zz9".into())],
            "bot:beta",
            "done",
        )
        .await
        .is_err()
    );
    assert_eq!(
        world.mail.by_id(&waiting.id).unwrap().state,
        MessageState::Read
    );
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        checkpoint
    );
    read_all_of(&world.mail, "bot:beta").await;
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        checkpoint,
        "reading only leftovers appends nothing"
    );
}

#[tokio::test]
async fn a_post_keeps_every_side_effect_atomic_across_commit_failures() {
    let world = mail_world().await;
    let log = world.log().clone();
    let waiting = world.mail.leave(message("bot:beta", "bot:alpha")).await;
    let mut reply = message("bot:alpha", "bot:beta");
    reply.in_reply_to = Some(waiting.id.clone());
    let count = log.read_from(Position(0), 64).await.unwrap().len();
    log.inject(Fault::BetweenMembers).await;
    assert!(post_as_a_run(&world.mail, reply.clone()).await.is_err());
    assert_eq!(
        world.mail.by_id(&waiting.id).unwrap().state,
        MessageState::New
    );
    assert_eq!(log.read_from(Position(0), 64).await.unwrap().len(), count);
    post_as_a_run(&world.mail, reply)
        .await
        .expect("the reply lands");
    assert_eq!(
        world.mail.by_id(&waiting.id).unwrap().state,
        MessageState::Processed
    );
    assert_eq!(world.mail.all().len(), 2);
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        count + 1
    );
}

#[tokio::test]
async fn mail_history_survives_live_replay_and_snapshot() {
    for lost_acknowledgement in [false, true] {
        let world = mail_world().await;
        let log = world.log().clone();
        let posted = world.mail.leave(message("bot:beta", "bot:alpha")).await;
        if lost_acknowledgement {
            log.inject(Fault::LandedWithNoFence).await;
        }
        let id = posted.id.clone();
        let read = world
            .mail
            .writes
            .mail(
                Actor::Bot(EntityId("bot:beta".into())),
                Some("run-alpha".into()),
                move |post, at| post.read_one(&id, at),
            )
            .await;
        if lost_acknowledgement {
            assert!(matches!(read, Err(MailboxError::Indeterminate)));
        } else {
            read.unwrap();
        }
        finish_as_a_run(&world.mail, vec![posted.id.clone()], "bot:beta", "done")
            .await
            .unwrap();

        let steps = |image: &Seam| {
            let mut steps = None;
            assert!(image.lend_families(&mut |view| {
                steps = view.mail.letter(&posted.id).map(|held| held.steps.clone());
            }));
            steps.expect("the message is held")
        };
        let live = steps(&world.seam());
        assert_eq!(live.len(), 2);
        assert_eq!(live[1].notes.as_deref(), Some("done"));
        assert_eq!(live[1].session.as_deref(), Some("run-alpha"));
        assert_eq!(
            steps(&Seam::over(Arc::new(log.clone())).await.unwrap()),
            live
        );
        crate::log_snapshot::take_snapshot(&log, jiff::Timestamp::now())
            .await
            .unwrap();
        let restored = Seam::over(Arc::new(log)).await.unwrap();
        assert!(restored.boot_report().from_snapshot);
        assert_eq!(steps(&restored), live);
    }
}

/// A stated run dates the message, while the push window follows the wall clock.
#[tokio::test]
async fn a_push_uses_wall_time_while_the_post_keeps_the_stated_day() {
    use jojobot_domain::clock::Clock;
    let day = jiff::civil::date(2026, 1, 1);
    let clock = Clock::stating(day);
    let world = LogHarness::boot_at(clock, &Default::default(), &[]).await;
    let owner = EntityId("person:homer".into());
    world
        .writes
        .add_entity(NewEntity::new(owner.clone(), "Homer", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let mail = Mail {
        reads: world.reads.clone(),
        writes: world.writes.clone().pushing(),
    };
    let mut new = message(owner.as_str(), "jojobot");
    new.body = "clockneedle".into();
    new.sent_at = clock.now();
    let before = jiff::Timestamp::now();
    let posted = mail.leave(new).await;
    let after = jiff::Timestamp::now();
    assert_eq!(posted.sent_at.to_zoned(jiff::tz::TimeZone::UTC).date(), day);
    let mut due = None;
    assert!(world.writer().family_port().lend(&mut |view| {
        due = view
            .mail
            .letter(&posted.id)
            .and_then(|held| held.push.as_ref())
            .map(|push| push.first_due);
    }));
    let due = due.expect("a person's post queues a push");
    assert!(
        before <= due && due <= after,
        "push due {due} is outside wall-time write interval {before}..{after}"
    );
}

struct HeldMailReply {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    armed: std::sync::atomic::AtomicBool,
    committed: tokio::sync::Notify,
    release: tokio::sync::Notify,
}
impl jojobot_domain::log::projection::FamilyLender for HeldMailReply {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        self.inner.lend(read)
    }
}
#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for HeldMailReply {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.settle().await
    }
    async fn submit(
        &self,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.submit(members, at).await?;
        if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.committed.notify_one();
            self.release.notified().await;
        }
        Ok(())
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
}
#[derive(Default)]
struct MailPublication(Mutex<Vec<Vec<Change>>>);
#[async_trait::async_trait]
impl Subscriber for MailPublication {
    async fn changed(&self, changes: &[Change]) {
        self.0.lock().unwrap().push(changes.to_vec());
    }
}

#[tokio::test]
async fn every_mail_command_publishes_its_committed_state_after_its_caller_is_cancelled() {
    use jojobot_domain::log::projection::FamilyLender;
    use jojobot_domain::mailbox::TakenBy;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    for command in ["post", "read_box", "read_one", "process", "quarantine"] {
        let world = mail_world().await;
        let first = world.mail.leave(message("bot:beta", "bot:alpha")).await;
        let writer = world.writer();
        writer.drain().await;
        let port = Arc::new(HeldMailReply {
            inner: writer.family_port(),
            armed: AtomicBool::new(true),
            committed: Default::default(),
            release: Default::default(),
        });
        let writes =
            Writes::over_log(port.clone(), Default::default()).serialised_by(writer.serial());
        let seen = Arc::new(MailPublication::default());
        writer.subscribe_borrowed(Arc::downgrade(&seen) as _);
        let id = first.id.clone();
        let caller = tokio::spawn(async move {
            let beta = EntityId("bot:beta".into());
            let by = Actor::System("jojobot".into());
            match command {
                "post" => {
                    let new = message("bot:beta", "bot:alpha");
                    writes
                        .decide(by, None, move |turn| {
                            Ok::<_, MailboxError>((turn.post(&new, false)?, String::new()))
                        })
                        .await?;
                }
                "read_box" => {
                    writes
                        .mail(by, None, move |post, at| {
                            post.read_all(&beta, TakenBy::Reading, at)
                        })
                        .await?;
                }
                "read_one" => {
                    writes
                        .mail(by, None, move |post, at| post.read_one(&id, at))
                        .await?;
                }
                "process" => {
                    writes
                        .mail(by, None, move |post, at| {
                            post.finish(std::slice::from_ref(&id), &beta, Some("done"), at)
                        })
                        .await?;
                }
                "quarantine" => {
                    writes
                        .mail(by, None, move |post, at| {
                            post.set_aside(&id, &beta, "set aside", at)
                        })
                        .await?;
                }
                _ => unreachable!(),
            }
            Ok::<(), MailboxError>(())
        });
        tokio::time::timeout(Duration::from_secs(5), port.committed.notified())
            .await
            .expect(command);
        caller.abort();
        assert!(caller.await.unwrap_err().is_cancelled(), "{command}");
        port.release.notify_one();
        tokio::time::timeout(Duration::from_secs(5), writer.drain())
            .await
            .expect(command);
        {
            let batches = seen.0.lock().unwrap();
            assert!(
                matches!(batches.as_slice(), [changes] if matches!(changes.as_slice(), [Change::Appended(_)])),
                "{command}: {batches:?}"
            );
        }
        assert!(!port.armed.load(Ordering::SeqCst));
        let held = || world.mail.by_id(&first.id);
        match command {
            "post" => assert_eq!(world.mail.counts("bot:beta").new, 2),
            "read_box" | "read_one" => {
                assert_eq!(held().unwrap().state, MessageState::Read)
            }
            "process" => {
                assert_eq!(held().unwrap().state, MessageState::Processed);
                assert_eq!(held().unwrap().notes.as_deref(), Some("done"));
            }
            "quarantine" => {
                assert!(port.lend(&mut |view| {
                    assert!(view.mail.letter(&first.id).unwrap().aside.is_some());
                }));
            }
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn mail_mentions_use_the_shared_claims_state_before_and_after_a_rename() {
    use jojobot_domain::memory::{Override, mention};
    let world = LogHarness::boot(&Default::default(), &[]).await;
    let thing = world
        .writes
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let owner = EntityId("bot:bart".into());
    world
        .writes
        .add_entity(NewEntity::new(owner.clone(), "Bart", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let mut new = message("bot:bart", "bot:bart");
    new.body = "see @thing:alpha".into();
    new.subject = Some("see @thing:alpha".into());
    let first = world.mail.leave(new.clone()).await;
    let stored = format!("see {}{}", mention::MARK, thing.badge.unwrap());
    let port = world.writer().family_port();
    let held = |id: &MessageId| {
        let mut held = None;
        assert!(port.lend(&mut |view| held = view.mail.letter(id).cloned()));
        held.expect("the message is held")
    };
    let row = held(&first.id);
    assert_eq!(row.posted.body, stored);
    assert_eq!(row.posted.subject.as_deref(), Some(stored.as_str()));
    let emitted = row.posted.body;

    let logged = world.log().read_from(Position(0), 256).await.unwrap().len();
    let mut forged = new.clone();
    forged.body = emitted.clone();
    assert!(matches!(
        world.mail.try_leave(forged).await,
        Err(MailboxError::InvalidMessage(_))
    ));
    let mut forged = new.clone();
    forged.subject = Some(emitted.clone());
    assert!(matches!(
        world.mail.try_leave(forged).await,
        Err(MailboxError::InvalidMessage(_))
    ));
    assert!(matches!(
        finish_as_a_run(&world.mail, vec![first.id.clone()], "bot:bart", &emitted).await,
        Err(MailboxError::InvalidMessage(_))
    ));
    let (id, to, reason) = (first.id.clone(), owner.clone(), emitted.clone());
    assert!(matches!(
        world
            .mail
            .writes
            .mail(Actor::System("jojobot".into()), None, move |post, at| {
                post.set_aside(&id, &to, &reason, at)
            })
            .await,
        Err(MailboxError::InvalidMessage(_))
    ));
    assert_eq!(
        world.log().read_from(Position(0), 256).await.unwrap().len(),
        logged
    );
    let mut bare = message("bot:bart", "bot:bart");
    bare.body = format!("a bare {} marker", mention::MARK);
    let allowed = world.mail.leave(bare.clone()).await;
    assert_eq!(allowed.body, bare.body);
    world.mail.finish(&first.id, Some("see @thing:alpha")).await;
    assert_eq!(held(&first.id).notes.as_deref(), Some(stored.as_str()));
    world
        .writes
        .rename_entity(
            &EntityId("thing:alpha".into()),
            &EntityId("thing:beta".into()),
            None,
            jiff::civil::date(2026, 11, 1),
            Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(world.mail.by_id(&first.id).unwrap().body, "see @thing:beta");
    let delivered = world.mail.read(&first.id).await;
    assert_eq!(
        delivered.message.subject.as_deref(),
        Some("see @thing:beta")
    );
    assert_eq!(delivered.message.notes.as_deref(), Some("see @thing:beta"));
    let old = world.mail.leave(new.clone()).await;
    assert_eq!(old.body, "see @thing:alpha (no such handle)");
    assert_eq!(held(&old.id).posted.body, "see @thing:alpha");
    new.body = "see @thing:beta".into();
    new.subject = Some("see @thing:beta".into());
    let current = world.mail.leave(new).await;
    assert_eq!(current.body, "see @thing:beta");
    assert_eq!(held(&current.id).posted.body, stored);
    world
        .writes
        .rename_entity(
            &owner,
            &EntityId("bot:milhouse".into()),
            None,
            jiff::civil::date(2026, 11, 1),
            Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .unwrap();
    let sent: Vec<Message> = world.mail.ask(|post| {
        post.sent_by("bot:milhouse")
            .into_iter()
            .filter_map(|(_, letter)| post.message(letter))
            .collect()
    });
    assert_eq!(sent.len(), 4);
    assert!(sent.iter().all(|message| message.sender == "bot:milhouse"));
    assert!(sent.iter().any(|message| message.id == first.id));
    assert!(matches!(held(&first.id).posted.sender, Sender::Object(_)));
}

/// A committed batch can leave a partial image when its interpreter fails.
#[tokio::test]
async fn a_mail_commit_apply_failure_withholds_the_image_until_replay() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let before = seam.lock("repair").0.applied;
    let members = [vec![posted_to_homer()], mail()].concat();
    seam.submit_members(
        [
            Seam::members(vec![spent()], claims_events()),
            members.clone(),
        ]
        .concat(),
        at(1),
    )
    .await
    .unwrap();
    let batches = log.read_from(before, 16).await.unwrap();
    let range = batches[0].range();
    // Re-enter the post-append boundary with the first mail member already applied.
    // The log itself remains the valid batch the writer emitted.
    {
        let (mut held, _hold) = seam.lock_mut("repair");
        held.applied = before;
        std::sync::Arc::make_mut(&mut held.projection).mail = Default::default();
        std::sync::Arc::make_mut(&mut held.projection)
            .apply(&members[0], range.first)
            .unwrap();
    }
    seam.applied_commit(StoredBatch::committed(range, members, false));
    assert_eq!(seam.lock("repair").0.applied, before);
    assert!(seam.behind(), "a failed apply must require recovery");
    assert!(!seam.lend_families(&mut |_| panic!("partial image was lent")));
    seam.settle().await.unwrap();
    assert!(!seam.behind());
    assert_applied(&seam);
    assert_eq!(seam.lock("repair").0.applied, range.last);
}

#[tokio::test]
async fn a_mail_commit_with_an_unappliable_prepared_event_appends_nothing() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let before = log.read_from(Position(0), 16).await.unwrap();
    let mut members = mail();
    // A push for a message nobody holds cannot be applied.
    let mut unheld = members[0].clone();
    if let Member::Mail(event) = &mut unheld {
        event.payload = MailEvent::PushQueued {
            message: MessageId("nobody".into()),
            due_at: at(1),
        };
    }
    members.push(unheld);
    let error = seam
        .submit_members(
            [Seam::members(vec![spent()], claims_events()), members].concat(),
            at(1),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, LedgerError::Refused(_)), "{error:?}");
    assert_eq!(log.read_from(Position(0), 16).await.unwrap(), before);
    assert!(seam.lend_families(&mut |state| {
        assert!(!state.mail.import_completed());
        assert!(state.claims.resolve("person:homer").is_none());
    }));
}

/// **A post to a person queues a push only where a notifier is configured.**
#[tokio::test]
async fn a_post_to_a_person_queues_a_push_only_with_a_configured_notifier() {
    for pushing in [true, false] {
        let world = LogHarness::boot(&Default::default(), &[]).await;
        world
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:homer".into()),
                "Homer",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let mail = Mail {
            reads: world.mail.reads.clone(),
            writes: if pushing {
                world.writes.clone().pushing()
            } else {
                world.writes.clone()
            },
        };
        let posted = mail.leave(message("person:homer", "jojobot")).await;
        let owed = mail.ask(|post| post.mail.letter(&posted.id).unwrap().push.is_some());
        assert_eq!(owed, pushing);
        let queued = world
            .log()
            .read_from(Position(0), 256)
            .await
            .unwrap()
            .iter()
            .flat_map(|batch| batch.members())
            .filter_map(|bytes| crate::family_codec::decode_own::<MailEvent>(bytes).unwrap())
            .any(|event| {
                matches!(event.payload, MailEvent::PushQueued { message, .. } if message == posted.id)
            });
        assert_eq!(queued, pushing);
    }
}

/// **A post is answered while a read of the State is still running**, such as a search of the
/// mail. A read works on its own copy of the State, so no write waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_post_is_answered_while_a_read_of_the_state_is_still_running() {
    let world = mail_world().await;
    let reads = world.mail.reads.clone();
    let (reading, is_reading) = std::sync::mpsc::channel();
    let (answered, is_answered) = std::sync::mpsc::channel::<()>();
    let reader = std::thread::spawn(move || {
        reads.over(|_| {
            reading.send(()).unwrap();
            is_answered.recv_timeout(std::time::Duration::from_secs(10))
        })
    });
    is_reading.recv().unwrap();

    post_as_a_run(&world.mail, message("bot:beta", "bot:alpha"))
        .await
        .unwrap();
    // The reader has given up by now if the post had to wait for it.
    let _ = answered.send(());
    let still_reading = reader.join().unwrap().expect("the State answers");
    assert_eq!(still_reading, Ok(()), "the post waited for the read");
}
