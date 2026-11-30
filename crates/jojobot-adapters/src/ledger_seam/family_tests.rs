//! Mixed-family batches share admission, append, recovery and replay.

use std::sync::{Arc, Mutex};

use jojobot_domain::log::mail::{BoxId, MailEvent};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{Event, LogStore, Position};
use jojobot_domain::mailbox::MailboxName;

use super::Seam;
use super::fixtures::{actor, at, claims_events, homer, request_id, spent};
use super::logstore_tests::booted;
use crate::ledger_log::LedgerError;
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
    seam.submit_members(None, vec![spent()], claims_events(), mail(), at(1))
        .await
        .unwrap();
    assert_applied(&seam);
    let batches = log.read_from(Position(0), 16).await.unwrap();
    assert_eq!(batches.len(), 2, "the import and one mixed write");
    assert_eq!(batches[1].members().len(), 5);
    let replayed = Seam::over(Arc::new(log), &[]).await.unwrap();
    assert_applied(&replayed);
}

#[tokio::test]
async fn a_mail_batch_that_does_not_commit_moves_no_family() {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    log.inject(Fault::BetweenMembers).await;
    assert!(
        seam.submit_members(None, vec![spent()], claims_events(), mail(), at(1))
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
        .submit_members(None, vec![spent()], claims_events(), mail(), at(1))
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
            if let Change::Appended(range) = change {
                assert_applied(&self.seam);
                self.ranges.lock().unwrap().push(*range);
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
            seam.submit_members(None, vec![spent()], claims_events(), mail(), at(1))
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
    seam.submit_members(None, Vec::new(), Vec::new(), vec![completion], at(1))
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
    let replay = Seam::over(Arc::new(log.clone()), &[]).await.unwrap();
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
                |bytes| match crate::family_codec::decode_member(bytes).unwrap() {
                    Some(Member::Mail(event))
                        if matches!(event.payload, MailEvent::MessagePosted(_)) =>
                    {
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
            Vec::new(),
            Vec::new(),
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
                if let Some(Member::Mail(event)) =
                    crate::family_codec::decode_member(bytes).unwrap()
                {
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
        check(&Seam::over(Arc::new(log.clone()), &[]).await.unwrap());
        crate::log_snapshot::take_snapshot(&log, at(7))
            .await
            .unwrap();
        let restored = Seam::over(Arc::new(log), &[]).await.unwrap();
        assert!(restored.boot_report().from_snapshot);
        check(&restored);
    }
}
