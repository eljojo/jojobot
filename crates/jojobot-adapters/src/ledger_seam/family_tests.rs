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
