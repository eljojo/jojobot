//! Mixed-family batches share admission, append, recovery and replay.

use std::sync::{Arc, Mutex};

use jojobot_domain::log::mail::{BoxId, MailEvent, Sender};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{Event, LogStore, Position};
use jojobot_domain::mailbox::MailboxName;

use super::Seam;
use super::fixtures::{actor, at, claims_events, homer, request_id, spent};
use super::logstore_tests::booted;
use crate::ledger_log::LedgerError;
use crate::replica::StoredBatch;
use crate::writer::publish::{Change, Subscriber};

fn mail() -> Vec<Member> {
    [
        MailEvent::MailboxCreated {
            box_id: BoxId("alpha".into()),
            name: MailboxName("homer".into()),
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
            part: None,
            occurred_at: None,
            written_at: Some(at(1)),
            imported_source_time: None,
            payload,
        })
    })
    .collect()
}

fn assert_applied(seam: &Seam) {
    assert!(seam.read(|state| state.lookup(&actor(), &request_id(), at(1)).is_some()));
    assert!(seam.lend_families(&mut |state, _| {
        assert_eq!(state.claims.resolve("person:homer"), Some(&homer()));
        assert!(state.mail.import_completed());
        assert_eq!(
            state.mail.box_of(&BoxId("alpha".into())),
            Some((&MailboxName("homer".into()), &homer()))
        );
    }));
}

#[tokio::test]
async fn mail_and_claims_and_the_receipt_commit_as_one_batch_and_replay() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    seam.submit_members(
        None,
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
            None,
            [Seam::members(vec![spent()], claims_events()), mail()].concat(),
            at(1)
        )
        .await
        .is_err()
    );
    assert!(seam.read(|state| state.lookup(&actor(), &request_id(), at(1)).is_none()));
    assert!(seam.lend_families(&mut |state, _| {
        assert!(state.claims.resolve("person:homer").is_none());
        assert!(state.mail.boxes().next().is_none());
        assert!(!state.mail.import_completed());
    }));
    assert_eq!(log.read_from(Position(0), 16).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_lost_mail_acknowledgement_settles_every_family_before_answering() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    log.inject(Fault::LostAcknowledgement).await;
    let answer = seam
        .submit_members(
            None,
            [Seam::members(vec![spent()], claims_events()), mail()].concat(),
            at(1),
        )
        .await;
    assert_eq!(answer, Err(LedgerError::Indeterminate));
    assert!(!seam.behind());
    assert_applied(&seam);
    assert_eq!(log.read_from(Position(0), 16).await.unwrap().len(), 2);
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
                None,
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
    jojobot_domain::mailbox::NewMessage {
        mailbox: MailboxName(to.into()),
        body: "mail for @bot:alpha".into(),
        subject: None,
        sender: from.into(),
        sent_at: at(3),
        in_reply_to: None,
        supersedes: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: Some("run-alpha".into()),
    }
}

#[tokio::test]
async fn a_mailbox_owner_of_a_declared_kind_uses_the_states_vocabulary() {
    use jojobot_domain::log::testing::kind_object_events;
    use jojobot_domain::mailbox::{Guarded, MailboxError};
    use jojobot_domain::memory::types::Origin;
    use jojobot_domain::memory::{EntityId, NewEntity};

    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let declaration =
        world.read_claims(|state| kind_object_events(state, "figurine", Some(Origin::Declared)));
    world.submit_events(declaration).await;
    assert!(
        world
            .reads
            .declared_kinds()
            .await
            .expect("the State's vocabulary reads")
            .contains(&("figurine".into(), Origin::Declared))
    );
    let owner = EntityId("figurine:alpha".into());
    world
        .writes
        .add_entity(NewEntity::new(owner.clone(), "Alpha", "fixture"))
        .await
        .expect("the declared-kind owner write answers")
        .written()
        .expect("the owner is admitted");
    let name = MailboxName("alpha".into());

    // A token interned by another State does not become this State's vocabulary.
    let other = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    assert!(matches!(
        other.mail.create_mailbox(&name, &owner, None).await,
        Err(MailboxError::InvalidName(_))
    ));
    assert!(other.mail.list_mailboxes().await.unwrap().is_empty());

    let created = world
        .mail
        .create_mailbox(&name, &owner, None)
        .await
        .expect("a kind the State declares is valid for a box owner");
    let Guarded::Written(created) = created else {
        panic!("the declared-kind owner is known: {created:?}");
    };
    assert_eq!(created.owner, owner);
    assert_eq!(created.name, name);
    assert_eq!(
        world.mail.list_mailboxes().await.expect("the box reads"),
        [created]
    );
}

#[tokio::test]
async fn the_mail_handle_queues_pushes_only_with_a_configured_notifier() {
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::memory::{EntityId, NewEntity};
    for pushing in [true, false] {
        let world = LogHarness::boot(
            &jojobot_domain::memory::owned::Provisions::default(),
            &jojobot_domain::memory::kinds::shipped_declarations(),
        )
        .await;
        let owner = EntityId("person:homer".into());
        world
            .writes
            .add_entity(NewEntity::new(owner.clone(), "Homer", "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
        let handle = if pushing {
            (*world.mail).clone().pushing()
        } else {
            (*world.mail).clone()
        };
        handle
            .create_mailbox(&MailboxName("homer".into()), &owner, None)
            .await
            .unwrap()
            .written()
            .unwrap();
        let mut new = message("homer", "jojobot");
        new.body = "pushneedle".into();
        let posted = handle.post_message(new).await.unwrap().written().unwrap();
        let port = world.writer().family_port();
        assert!(port.lend(&mut |view| {
            assert_eq!(view.mail.push_of(&posted.id).is_some(), pushing);
        }));
        let events = world.log().read_from(Position(0), 256).await.unwrap();
        let queued = events
            .iter()
            .flat_map(|batch| batch.members())
            .filter_map(|bytes| crate::family_codec::decode_own::<MailEvent>(bytes).unwrap())
            .any(|event| {
                matches!(event.payload,
                    MailEvent::PushQueued { message, .. } if message == posted.id
                )
            });
        assert_eq!(queued, pushing);
    }
}

async fn mail_handle(log: &InMemoryLog) -> (Arc<Seam>, jojobot_domain::log::mail::Mail) {
    let seam = booted(log).await;
    for handle in ["bot:alpha", "bot:beta"] {
        let id = jojobot_domain::handle::draw(16);
        let events = super::logstore_tests::creating(&seam, handle, &id);
        seam.submit(Vec::new(), events, at(1)).await.unwrap();
    }
    let completion = mail().pop().unwrap();
    seam.submit_members(None, vec![completion], at(1))
        .await
        .unwrap();
    let writer = crate::writer::Writer::default();
    let handle = jojobot_domain::log::mail::Mail::over_log(
        Arc::new(super::SeamPort(seam.clone())),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    for name in ["alpha", "beta"] {
        assert!(matches!(
            handle
                .create_mailbox(
                    &MailboxName(name.into()),
                    &jojobot_domain::memory::EntityId(format!("bot:{name}")),
                    None
                )
                .await
                .unwrap(),
            jojobot_domain::mailbox::Guarded::Written(_)
        ));
    }
    (seam, handle)
}

#[tokio::test]
async fn restored_mail_a_crlf_body_normalizes_to_plain_newlines() {
    use jojobot_domain::mailbox::Acting;

    let log = InMemoryLog::default();
    let (_, handle) = mail_handle(&log).await;
    let mut input = message("beta", "bot:alpha");
    input.body =
        "first\r\r\n\r\ncompare a & b, 1 < 2 > 0, keep &amp;\r\n\r\n```\na loose fence".into();
    input.subject = Some("<alpha> & beta | *gamma*".into());
    let expected = "first\n\ncompare a & b, 1 < 2 > 0, keep &amp;\n\n```\na loose fence";
    let posted = handle.post_message(input).await.unwrap().written().unwrap();
    assert_eq!(posted.body, expected);
    assert_eq!(posted.subject.as_deref(), Some("<alpha> & beta | *gamma*"));
    let delivered = handle
        .read_message(&posted.id, Acting::unnamed(at(4)))
        .await
        .unwrap();
    assert_eq!(delivered.message.body, expected);
    assert_eq!(delivered.message.subject, posted.subject);
}

#[tokio::test]
async fn restored_mail_a_delivery_orders_inside_one_second() {
    use jojobot_domain::mailbox::{Acting, TakenBy};

    let log = InMemoryLog::default();
    let (_, handle) = mail_handle(&log).await;
    for (body, nanos) in [("third", 500_000_000), ("second", 1), ("first", 0)] {
        let mut input = message("beta", "bot:alpha");
        input.body = body.into();
        input.sent_at = at(3) + jiff::SignedDuration::from_nanos(nanos);
        handle.post_message(input).await.unwrap().written().unwrap();
    }
    let delivery = handle
        .read_mailbox(
            &MailboxName("beta".into()),
            TakenBy::Reading,
            Acting::unnamed(at(4)),
        )
        .await
        .unwrap()
        .written()
        .unwrap();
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
    use jojobot_domain::mailbox::{Acting, MessageState, NOTES_BUDGET};

    let log = InMemoryLog::default();
    let (_, handle) = mail_handle(&log).await;
    let posted = handle
        .post_message(message("beta", "bot:alpha"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let notes = "x".repeat(NOTES_BUDGET);
    let processed = handle
        .mark_processed(
            &posted.id,
            &posted.mailbox,
            Some(&notes),
            Acting::unnamed(at(4)),
        )
        .await
        .unwrap();
    assert_eq!(processed.notes.as_deref(), Some(notes.as_str()));
    let read = handle
        .read_message(&posted.id, Acting::unnamed(at(5)))
        .await
        .unwrap();
    assert_eq!(read.message.state, MessageState::Processed);
    assert_eq!(read.message.notes.as_deref(), Some(notes.as_str()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restored_mail_simultaneous_replacements_of_one_message_land_exactly_one() {
    use jojobot_domain::mailbox::{Guarded, MailboxError, SupersedeRefusal};

    let log = InMemoryLog::default();
    let (_, handle) = mail_handle(&log).await;
    let handle = Arc::new(handle);
    let original = handle
        .post_message(message("beta", "bot:alpha"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let ready = Arc::new(tokio::sync::Barrier::new(4));
    let mut calls = tokio::task::JoinSet::new();
    for number in 0..4 {
        let handle = handle.clone();
        let ready = ready.clone();
        let mut input = message("beta", "bot:alpha");
        input.body = format!("replacement {number}");
        input.supersedes = Some(original.id.clone());
        calls.spawn(async move {
            ready.wait().await;
            handle.post_message(input).await
        });
    }
    let mut answers = Vec::new();
    while let Some(answer) = calls.join_next().await {
        answers.push(answer.unwrap());
    }
    let written: Vec<_> = answers
        .iter()
        .filter_map(|answer| match answer {
            Ok(Guarded::Written(message)) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(written.len(), 1, "{answers:?}");
    for answer in &answers {
        match answer {
            Ok(Guarded::Written(_)) => {}
            Err(MailboxError::CannotSupersede(SupersedeRefusal::AlreadySuperseded {
                by, ..
            })) => {
                assert_eq!(by, written[0].id.as_str());
            }
            other => panic!("unexpected replacement result: {other:?}"),
        }
    }
    let counted = handle
        .list_mailboxes()
        .await
        .unwrap()
        .into_iter()
        .find(|mailbox| mailbox.name == original.mailbox)
        .unwrap()
        .counts;
    assert_eq!((counted.total(), counted.superseded), (2, 1));
    let stored = handle.scan_messages().await.unwrap();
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
async fn the_mail_handle_commits_post_closure_delivery_and_request_as_one_batch() {
    use jojobot_domain::mailbox::{Acting, Guarded, MessageId, MessageState};
    use jojobot_domain::memory::EntityId;
    use jojobot_domain::request::{self, Request, Scope};
    let log = InMemoryLog::default();
    let (seam, handle) = mail_handle(&log).await;
    let Guarded::Written(answered) = handle
        .post_message(message("beta", "bot:alpha"))
        .await
        .unwrap()
    else {
        panic!("a post");
    };
    let Guarded::Written(waiting) = handle
        .post_message(message("beta", "bot:alpha"))
        .await
        .unwrap()
    else {
        panic!("a post");
    };
    let before = log.read_from(Position(0), 64).await.unwrap();
    let mut reply = message("alpha", "bot:beta");
    reply.in_reply_to = Some(answered.id.clone());
    let scope = Scope::new(Request {
        bot: EntityId("bot:beta".into()),
        id: request::RequestId::parse("alpha-mail").unwrap(),
        verb: "post_message".into(),
        digest: "alpha".into(),
    });
    let Guarded::Written(posting) = request::within(
        scope.clone(),
        request::armed(handle.post(reply, Acting::by("run-alpha", at(4)))),
    )
    .await
    .unwrap() else {
        panic!("a reply");
    };
    assert_eq!(posting.answered, Some(answered.id.clone()));
    assert_eq!(
        posting.delivered.as_slice(),
        std::slice::from_ref(&waiting.id)
    );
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
    assert!(
        events
            .iter()
            .all(|event| event.request.as_ref().map(|id| id.0.as_str()) == Some("alpha-mail"))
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
                at(4),
            )
            .is_some()
    }));
    let replay = Seam::over(Arc::new(log.clone())).await.unwrap();
    let replayed = jojobot_domain::log::mail::Mail::over_log(
        Arc::new(super::SeamPort(replay)),
        jojobot_domain::clock::Clock::Real,
    );
    assert_eq!(
        handle.scan_messages().await.unwrap(),
        replayed.scan_messages().await.unwrap()
    );
    let history = replayed.message_history(&answered.id).await.unwrap();
    assert_eq!(
        history.last().unwrap().by_session.as_deref(),
        Some("run-alpha")
    );
    let checkpoint = batches.len();
    assert!(
        handle
            .process(
                &[waiting.id.clone(), MessageId("zz9".into())],
                &MailboxName("beta".into()),
                Some("done"),
                Acting::unnamed(at(5))
            )
            .await
            .is_err()
    );
    assert_eq!(
        handle
            .message_by_id(&waiting.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        MessageState::Read
    );
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        checkpoint
    );
    handle
        .read_mailbox(
            &MailboxName("beta".into()),
            jojobot_domain::mailbox::TakenBy::Reading,
            Acting::unnamed(at(5)),
        )
        .await
        .unwrap();
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        checkpoint,
        "reading only leftovers appends nothing"
    );
}

#[tokio::test]
async fn the_mail_handle_keeps_every_side_effect_atomic_across_commit_failures() {
    use jojobot_domain::mailbox::{Acting, Guarded, MailboxError, MessageState};
    let log = InMemoryLog::default();
    let (_, handle) = mail_handle(&log).await;
    let Guarded::Written(waiting) = handle
        .post_message(message("beta", "bot:alpha"))
        .await
        .unwrap()
    else {
        panic!("a post");
    };
    let mut reply = message("alpha", "bot:beta");
    reply.in_reply_to = Some(waiting.id.clone());
    let count = log.read_from(Position(0), 64).await.unwrap().len();
    log.inject(Fault::BetweenMembers).await;
    assert!(
        handle
            .post(reply.clone(), Acting::by("run-alpha", at(4)))
            .await
            .is_err()
    );
    assert_eq!(
        handle
            .message_by_id(&waiting.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        MessageState::New
    );
    assert_eq!(log.read_from(Position(0), 64).await.unwrap().len(), count);
    log.inject(Fault::LostAcknowledgement).await;
    assert!(matches!(
        handle.post(reply, Acting::by("run-alpha", at(4))).await,
        Err(MailboxError::Indeterminate)
    ));
    assert_eq!(
        handle
            .message_by_id(&waiting.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        MessageState::Processed
    );
    assert_eq!(handle.scan_messages().await.unwrap().len(), 2);
    assert_eq!(
        log.read_from(Position(0), 64).await.unwrap().len(),
        count + 1
    );
}

#[tokio::test]
async fn mail_history_positions_follow_members_through_live_replay_and_snapshot() {
    use jojobot_domain::log::mail::{Imported, ImportedState, ImportedStep};
    use jojobot_domain::mailbox::{Acting, Guarded, MailboxError, MessageId};

    for lost_acknowledgement in [false, true] {
        let log = InMemoryLog::default();
        let (seam, handle) = mail_handle(&log).await;
        let Guarded::Written(posted) = handle
            .post_message(message("beta", "bot:alpha"))
            .await
            .unwrap()
        else {
            panic!("a post");
        };
        if lost_acknowledgement {
            log.inject(Fault::LostAcknowledgement).await;
        }
        let read = handle
            .read_message(&posted.id, Acting::by("run-alpha", at(4)))
            .await;
        if lost_acknowledgement {
            assert!(matches!(read, Err(MailboxError::Indeterminate)));
        } else {
            read.unwrap();
        }
        handle
            .process(
                std::slice::from_ref(&posted.id),
                &MailboxName("beta".into()),
                Some("done"),
                Acting::by("run-alpha", at(5)),
            )
            .await
            .unwrap();

        // An import carries the history the live writer emitted, in one log member.
        let mut imported = None;
        seam.lend_families(&mut |view, _| {
            let history: Vec<ImportedStep> = serde_json::from_value(
                serde_json::to_value(view.mail.history(&posted.id)).unwrap(),
            )
            .unwrap();
            imported = Some(history);
        });
        let batches = log.read_from(Position(0), 64).await.unwrap();
        let original = batches
            .iter()
            .flat_map(|batch| batch.members())
            .find_map(
                |bytes| match crate::family_codec::decode_own::<MailEvent>(bytes).unwrap() {
                    Some(event) if matches!(event.payload, MailEvent::MessagePosted(_)) => {
                        Some(event)
                    }
                    _ => None,
                },
            )
            .unwrap();
        let MailEvent::MessagePosted(mut copy) = original.payload else {
            unreachable!();
        };
        let imported_id = MessageId("mail-alpha".into());
        copy.message = imported_id.clone();
        copy.thread_root = imported_id.clone();
        seam.submit_members(
            None,
            vec![Member::Mail(Event {
                payload: MailEvent::MessageImported(Box::new(Imported {
                    posted: *copy,
                    state: ImportedState::Processed,
                    taken_by: Some(jojobot_domain::mailbox::TakenBy::Reading),
                    notes: Some("done".into()),
                    history: imported.unwrap(),
                })),
                ..original
            })],
            at(6),
        )
        .await
        .unwrap();

        let mut expected = Vec::new();
        let mut import_position = None;
        for batch in log.read_from(Position(0), 64).await.unwrap() {
            for (index, bytes) in batch.members().iter().enumerate() {
                let position = batch.range().first.0 + index as u64;
                if let Some(event) = crate::family_codec::decode_own::<MailEvent>(bytes).unwrap() {
                    match event.payload {
                        MailEvent::MessageTransitioned(step) if step.message == posted.id => {
                            expected.push(position);
                        }
                        MailEvent::MessageImported(row) if row.posted.message == imported_id => {
                            import_position = Some(position);
                        }
                        _ => {}
                    }
                }
            }
        }
        assert_eq!(expected.len(), 2);
        assert!(expected[0] > 2, "physical positions differ from ordinals");
        let check = |image: &Seam| {
            assert!(image.lend_families(&mut |view, _| {
                for (id, positions) in [
                    (&posted.id, expected.clone()),
                    (&imported_id, vec![import_position.unwrap(); 2]),
                ] {
                    let history = serde_json::to_value(view.mail.history(id)).unwrap();
                    let steps = history.as_array().unwrap();
                    assert_eq!(steps.len(), positions.len());
                    for (step, position) in steps.iter().zip(positions) {
                        assert_eq!(step["position"], serde_json::json!(position));
                    }
                    assert_eq!(steps[1]["notes"], "done");
                }
            }));
        };
        check(&seam);
        check(&Seam::over(Arc::new(log.clone())).await.unwrap());
        crate::log_snapshot::take_snapshot(&log, at(7))
            .await
            .unwrap();
        let restored = Seam::over(Arc::new(log)).await.unwrap();
        assert!(restored.boot_report().from_snapshot);
        check(&restored);
    }
}

/// A stated run dates the message, while the push window follows the wall clock.
#[tokio::test]
async fn a_push_uses_wall_time_while_the_post_keeps_the_stated_day() {
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::clock::Clock;
    use jojobot_domain::memory::{EntityId, NewEntity};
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
    let mail = (*world.mail).clone().pushing();
    let name = MailboxName::named_for(&owner);
    mail.create_mailbox(&name, &owner, None)
        .await
        .unwrap()
        .written()
        .unwrap();
    let mut new = message(name.as_str(), "jojobot");
    new.body = "clockneedle".into();
    new.sent_at = clock.now();
    let before = jiff::Timestamp::now();
    let posted = mail.post_message(new).await.unwrap().written().unwrap();
    let after = jiff::Timestamp::now();
    assert_eq!(posted.sent_at.to_zoned(jiff::tz::TimeZone::UTC).date(), day);
    let mut due = None;
    assert!(world.writer().family_port().lend(&mut |view| {
        due = view.mail.push_of(&posted.id).map(|push| push.first_due);
    }));
    let due = due.expect("a configured person's post queues a push");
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
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.submit(receipt, members, at).await?;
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
    use jojobot_domain::log::mail::Mail;
    use jojobot_domain::log::projection::FamilyLender;
    use jojobot_domain::mailbox::{Acting, MessageState, TakenBy};
    use jojobot_domain::memory::{EntityId, NewEntity};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    for command in [
        "create",
        "repoint",
        "post",
        "read_box",
        "read_one",
        "process",
        "quarantine",
    ] {
        let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
        for name in ["alpha", "beta", "gamma", "delta"] {
            let mut new = NewEntity::new(EntityId(format!("bot:{name}")), name, "fixture");
            let answer = world.writes.add_entity(new.clone()).await.unwrap();
            if let jojobot_domain::memory::Guarded::Blocked {
                attempted,
                candidates,
            } = answer
            {
                assert_eq!(name, "delta");
                assert_eq!(attempted, new.id);
                assert!(!candidates.is_empty());
                new.override_token = Some(jojobot_domain::memory::guard::override_token(
                    &attempted,
                    &candidates,
                ));
                new.override_reason = Some("Distinct actors for the mail command fixture".into());
                world
                    .writes
                    .add_entity(new)
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
            }
        }
        for name in ["alpha", "beta"] {
            world
                .mail
                .create_mailbox(
                    &MailboxName(name.into()),
                    &EntityId(format!("bot:{name}")),
                    None,
                )
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let first = world
            .mail
            .post_message(message("beta", "bot:alpha"))
            .await
            .unwrap()
            .written()
            .unwrap();
        let writer = world.writer();
        let port = Arc::new(HeldMailReply {
            inner: writer.family_port(),
            armed: AtomicBool::new(true),
            committed: Default::default(),
            release: Default::default(),
        });
        let mail = Mail::over_log(port.clone(), Default::default()).serialised_by(writer.serial());
        let seen = Arc::new(MailPublication::default());
        writer.subscribe_borrowed(Arc::downgrade(&seen) as _);
        let id = first.id.clone();
        let caller = tokio::spawn(async move {
            let beta = MailboxName("beta".into());
            match command {
                "create" => {
                    mail.create_mailbox(
                        &MailboxName("gamma".into()),
                        &EntityId("bot:gamma".into()),
                        None,
                    )
                    .await?
                    .written()
                    .unwrap();
                }
                "repoint" => {
                    mail.repoint_owner(&EntityId("bot:beta".into()), &EntityId("bot:delta".into()))
                        .await?
                        .unwrap();
                }
                "post" => {
                    mail.post_message(message("beta", "bot:alpha"))
                        .await?
                        .written()
                        .unwrap();
                }
                "read_box" => {
                    mail.read_mailbox(&beta, TakenBy::Reading, Acting::anyone_anytime())
                        .await?
                        .written()
                        .unwrap();
                }
                "read_one" => {
                    mail.read_message(&id, Acting::anyone_anytime()).await?;
                }
                "process" => {
                    mail.mark_processed(&id, &beta, Some("done"), Acting::anyone_anytime())
                        .await?;
                }
                "quarantine" => {
                    mail.quarantine(&id, &beta, "set aside", Acting::anyone_anytime())
                        .await?;
                }
                _ => unreachable!(),
            }
            Ok::<(), jojobot_domain::mailbox::MailboxError>(())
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
        let batches = seen.0.lock().unwrap();
        assert!(
            matches!(batches.as_slice(), [changes] if matches!(changes.as_slice(), [Change::Appended(_)])),
            "{command}: {batches:?}"
        );
        assert!(!port.armed.load(Ordering::SeqCst));
        assert!(port.lend(&mut |view| {
            let beta = view.mail.box_named(&MailboxName("beta".into()));
            match command {
                "create" => assert!(view.mail.box_named(&MailboxName("gamma".into())).is_some()),
                "repoint" => {
                    assert!(beta.is_none());
                    assert!(view.mail.box_named(&MailboxName("delta".into())).is_some());
                }
                "post" => assert_eq!(view.mail.counts(beta.unwrap()).unwrap().new, 2),
                "read_box" | "read_one" => {
                    assert_eq!(view.mail.served_state(&first.id), Some(MessageState::Read))
                }
                "process" => {
                    assert_eq!(
                        view.mail.served_state(&first.id),
                        Some(MessageState::Processed)
                    );
                    assert_eq!(view.mail.notes(&first.id), Some("done"));
                }
                "quarantine" => assert!(view.mail.set_aside(&first.id).is_some()),
                _ => unreachable!(),
            }
        }));
    }
}

#[tokio::test]
async fn mail_mentions_use_the_shared_claims_state_before_and_after_a_rename() {
    use jojobot_domain::memory::{EntityId, NewEntity, Override, mention};
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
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
    let name = MailboxName("bart".into());
    world
        .mail
        .create_mailbox(&name, &owner, None)
        .await
        .unwrap()
        .written()
        .unwrap();
    let mut new = message("bart", "bot:bart");
    new.body = "see @thing:alpha".into();
    new.subject = Some("see @thing:alpha".into());
    let first = world
        .mail
        .post_message(new.clone())
        .await
        .unwrap()
        .written()
        .unwrap();
    let stored = format!("see {}{}", mention::MARK, thing.badge.unwrap());
    let port = world.writer().family_port();
    let mut emitted = None;
    assert!(port.lend(&mut |view| {
        let row = view.mail.posted(&first.id).unwrap();
        assert_eq!(row.body, stored);
        assert_eq!(row.subject.as_deref(), Some(stored.as_str()));
        emitted = Some(row.body.clone());
    }));
    let emitted = emitted.unwrap();
    let unchanged = world.mail.changes();
    let mut forged = new.clone();
    forged.body = emitted.clone();
    assert!(matches!(
        world.mail.post_message(forged).await,
        Err(jojobot_domain::mailbox::MailboxError::InvalidMessage(_))
    ));
    let mut forged = new.clone();
    forged.subject = Some(emitted.clone());
    assert!(matches!(
        world.mail.post_message(forged).await,
        Err(jojobot_domain::mailbox::MailboxError::InvalidMessage(_))
    ));
    assert!(matches!(
        world
            .mail
            .mark_processed(
                &first.id,
                &name,
                Some(&emitted),
                jojobot_domain::mailbox::Acting::anyone_anytime()
            )
            .await,
        Err(jojobot_domain::mailbox::MailboxError::InvalidMessage(_))
    ));
    assert!(matches!(
        world
            .mail
            .quarantine(
                &first.id,
                &name,
                &emitted,
                jojobot_domain::mailbox::Acting::anyone_anytime()
            )
            .await,
        Err(jojobot_domain::mailbox::MailboxError::InvalidMessage(_))
    ));
    assert_eq!(world.mail.changes(), unchanged);
    let mut bare = message("bart", "bot:bart");
    bare.body = format!("a bare {} marker", mention::MARK);
    let allowed = world
        .mail
        .post_message(bare.clone())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(allowed.body, bare.body);
    world
        .mail
        .mark_processed(
            &first.id,
            &name,
            Some("see @thing:alpha"),
            jojobot_domain::mailbox::Acting::anyone_anytime(),
        )
        .await
        .unwrap();
    assert!(port.lend(&mut |view| assert_eq!(view.mail.notes(&first.id), Some(stored.as_str()))));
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
    assert_eq!(
        world
            .mail
            .message_by_id(&first.id)
            .await
            .unwrap()
            .unwrap()
            .body,
        "see @thing:beta"
    );
    let delivered = world
        .mail
        .read_message(&first.id, jojobot_domain::mailbox::Acting::anyone_anytime())
        .await
        .unwrap();
    assert_eq!(
        delivered.message.subject.as_deref(),
        Some("see @thing:beta")
    );
    assert_eq!(delivered.message.notes.as_deref(), Some("see @thing:beta"));
    let old = world
        .mail
        .post_message(new.clone())
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(old.body, "see @thing:alpha (no such handle)");
    assert!(
        port.lend(&mut |view| assert_eq!(
            view.mail.posted(&old.id).unwrap().body,
            "see @thing:alpha"
        ))
    );
    new.body = "see @thing:beta".into();
    new.subject = Some("see @thing:beta".into());
    let current = world
        .mail
        .post_message(new)
        .await
        .unwrap()
        .written()
        .unwrap();
    assert_eq!(current.body, "see @thing:beta");
    assert!(port.lend(&mut |view| assert_eq!(view.mail.posted(&current.id).unwrap().body, stored)));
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
    let sent = world.mail.sent_by(&["bot:milhouse"]).await.unwrap();
    assert_eq!(sent.len(), 4);
    assert!(sent.iter().all(|message| message.sender == "bot:milhouse"));
    assert!(sent.iter().any(|message| message.id == first.id));
    assert!(port.lend(&mut |view| assert!(matches!(
        view.mail.posted(&first.id).unwrap().sender,
        Sender::Object(_)
    ))));
}

/// A committed batch can leave a partial image when its interpreter fails.
#[tokio::test]
async fn a_mail_commit_apply_failure_withholds_the_image_until_replay() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let before = seam.lock("repair").0.replica.applied;
    let members = mail();
    seam.submit_members(
        None,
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
        held.replica.applied = before;
        held.replica.projection.mail = Default::default();
        held.replica
            .projection
            .apply(&members[0], range.first)
            .unwrap();
    }
    seam.applied_commit(StoredBatch::committed(range, members, false));
    assert_eq!(seam.lock("repair").0.replica.applied, before);
    assert!(seam.behind(), "a failed apply must require recovery");
    assert!(!seam.lend_families(&mut |_, _| panic!("partial image was lent")));
    seam.settle().await.unwrap();
    assert!(!seam.behind());
    assert_applied(&seam);
    assert_eq!(seam.lock("repair").0.replica.applied, range.last);
}

#[tokio::test]
async fn a_mail_commit_with_an_unappliable_prepared_event_appends_nothing() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let before = log.read_from(Position(0), 16).await.unwrap();
    let mut members = mail();
    members.push(members[0].clone());
    let error = seam
        .submit_members(
            None,
            [Seam::members(vec![spent()], claims_events()), members].concat(),
            at(1),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, LedgerError::Refused(_)), "{error:?}");
    assert_eq!(log.read_from(Position(0), 16).await.unwrap(), before);
    assert!(seam.lend_families(&mut |state, _| {
        assert!(state.mail.boxes().next().is_none());
        assert!(state.claims.resolve("person:homer").is_none());
    }));
}
