//! Mail emitted through the real row adapter survives bounded import batches.
use std::sync::Arc;

use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::mail_import::{ImportOutcome, import_mail_once, read_rows};
use jojobot_adapters::owners::MemoryOwners;
use jojobot_adapters::testing::{TestStore, shared_database, stored_members};
use jojobot_domain::log::mail::{BoxId, MailEvent, PushEnd, State};
use jojobot_domain::mailbox::{Acting, MailboxName, Mailboxes, NewMessage, TakenBy};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::push::Outbox;

#[tokio::test]
async fn mail_import_real_rows_keep_delivery_metadata_pending_pushes_and_batch_bounds() {
    let pool = shared_database("mail-import-bounds").await.unwrap();
    let memory = TestStore::open(&pool).await;
    let alpha = EntityId("bot:alpha".into());
    let beta = EntityId("person:beta".into());
    let gamma = EntityId("bot:gamma".into());
    for (id, name) in [(&alpha, "Alpha"), (&beta, "Beta"), (&gamma, "Gamma")] {
        memory
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let writer = memory.writer();
    let mail = DoltMailboxes::open(
        pool.clone(),
        Arc::new(MemoryOwners::new(memory.reads.clone())),
    )
    .with_writer(writer.clone())
    .pushing();
    let inbox = MailboxName("alpha".into());
    let private = MailboxName::named_for(&beta);
    for (name, owner) in [(&inbox, &alpha), (&private, &beta)] {
        mail.create_mailbox(name, owner, None)
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let at: jiff::Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
    let mut order = Vec::new();
    for index in 0..260 {
        let message = mail
            .post_message(NewMessage {
                mailbox: inbox.clone(),
                body: format!("alpha {index}"),
                subject: None,
                sender: "bot:gamma".into(),
                sent_at: at,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: Some(2),
                posted_by_session: Some("alpha".into()),
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        order.push(message.id);
    }
    mail.read_mailbox(&inbox, TakenBy::Posting, Acting::by("alpha", at))
        .await
        .unwrap()
        .written()
        .unwrap();
    mail.mark_processed(&order[0], &inbox, Some("done"), Acting::by("alpha", at))
        .await
        .unwrap();
    let push = mail
        .post_message(NewMessage {
            mailbox: private.clone(),
            body: "beta".into(),
            subject: Some("beta".into()),
            sender: "bot:gamma".into(),
            sent_at: at,
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    let next = at + jiff::SignedDuration::from_hours(1);
    mail.failed(&push.id, 1, next).await.unwrap();
    mail.failed(&push.id, 2, next).await.unwrap();
    let mut terminals = Vec::new();
    for outcome in [PushEnd::Sent, PushEnd::Abandoned] {
        let message = mail
            .post_message(NewMessage {
                mailbox: private.clone(),
                body: "terminal beta".into(),
                subject: None,
                sender: "bot:gamma".into(),
                sent_at: at,
                in_reply_to: None,
                supersedes: None,
                sender_mail_waiting_at_send: None,
                posted_by_session: None,
            })
            .await
            .unwrap()
            .written()
            .unwrap();
        mail.failed(&message.id, 1, next).await.unwrap();
        let finished_at = next + jiff::SignedDuration::from_mins(1);
        match outcome {
            PushEnd::Sent => mail.sent(&message.id, finished_at).await.unwrap(),
            PushEnd::Abandoned => mail.abandoned(&message.id, finished_at).await.unwrap(),
            _ => unreachable!(),
        }
        terminals.push((message.id, outcome, finished_at));
    }
    let mut tx = pool.begin().await.unwrap();
    let before = read_rows(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let known = memory.reads.list_entities(None).await.unwrap();
    let former = memory.reads.at(|state| state.former_handles()).unwrap();
    let outcome = import_mail_once(&writer, &pool, &known, &former, at)
        .await
        .unwrap();
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut events = Vec::new();
    let mut batches = 0;
    for payload in payloads {
        let mut own = 0;
        for bytes in stored_members(&payload) {
            if let Some(event) = jojobot_adapters::family_codec::decode_own::<MailEvent>(&bytes)
                .expect("a mail family member reads")
            {
                events.push(event.payload);
                own += 1;
            }
        }
        if own > 0 {
            assert!(own <= 256);
            batches += 1;
        }
    }
    assert_eq!(batches, 2);
    assert_eq!(
        outcome,
        ImportOutcome::Done {
            events: events.len()
        }
    );
    let state = State::replay(&events).unwrap();
    let id = BoxId("alpha".into());
    let counts = state.counts(&id).unwrap();
    assert_eq!((counts.new, counts.read, counts.processed), (0, 259, 1));
    let expected = order[1..].iter().collect::<Vec<_>>();
    assert_eq!(state.unprocessed(&id).collect::<Vec<_>>(), expected);
    assert_eq!(state.taken_by(&order[0]), Some(TakenBy::Posting));
    assert_eq!(state.notes(&order[0]), Some("done"));
    assert_eq!(state.history(&order[0]).len(), 2);
    let history = state.history(&order[0]);
    assert_eq!(history[0].ordinal, 1);
    assert_eq!(
        history[0].from,
        Some(jojobot_domain::mailbox::MessageState::New)
    );
    assert_eq!(history[1].ordinal, 2);
    assert_eq!(
        history[1].from,
        Some(jojobot_domain::mailbox::MessageState::Read)
    );
    assert_eq!(history[1].by_box.as_deref(), Some("alpha"));
    assert_eq!(history[1].session.as_deref(), Some("alpha"));
    let pending = state.push_of(&push.id).unwrap();
    assert_eq!(pending.attempts, 2);
    assert_eq!(pending.due, Some(next));
    assert!(pending.ended.is_none());
    assert_eq!(state.due_pushes(next).count(), 1);
    for (id, outcome, finished_at) in terminals {
        let terminal = state.push_of(&id).unwrap();
        assert_eq!(terminal.ended, Some((outcome, finished_at)));
        assert!(terminal.due.is_none());
        assert_eq!(
            terminal.attempts,
            if outcome == PushEnd::Sent { 2 } else { 1 }
        );
        let source_attempts: Vec<_> = before
            .attempts
            .iter()
            .filter(|row| row["message_id"].as_deref() == Some(id.as_str()))
            .collect();
        assert_eq!(source_attempts.len(), 2);
        assert_eq!(source_attempts[1]["ordinal"].as_deref(), Some("2"));
        assert_eq!(
            source_attempts[1]["attempted_at"]
                .as_ref()
                .unwrap()
                .parse::<jiff::Timestamp>()
                .unwrap(),
            finished_at
        );
    }
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(read_rows(&mut tx).await.unwrap(), before);
    tx.rollback().await.unwrap();
    assert_eq!(
        import_mail_once(&writer, &pool, &known, &former, at)
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
}
