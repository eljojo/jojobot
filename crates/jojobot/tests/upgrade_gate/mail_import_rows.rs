//! Compare the mail import with rows the last deployed build actually wrote.
use super::*;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::mail_import::{
    ImportOutcome, Rows, import_mail_once, mail_import_done, read_rows, require_mail_import,
};
use jojobot_adapters::owners::MemoryOwners;
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::mail::{BoxId, MailEvent, PushEnd, Sender, State};
use jojobot_domain::mailbox::Mailboxes;
use std::sync::Arc;

async fn rows(pool: &sqlx::MySqlPool) -> Rows {
    let mut tx = pool.begin().await.expect("read transaction");
    let rows = read_rows(&mut tx).await.expect("mail rows read");
    tx.rollback().await.expect("read transaction closes");
    rows
}

async fn imported_events(pool: &sqlx::MySqlPool) -> Vec<MailEvent> {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("stored batches read");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in jojobot_adapters::testing::stored_members(&payload) {
            if let Some(event) = jojobot_adapters::family_codec::decode_own::<MailEvent>(&bytes)
                .expect("mail family member")
            {
                assert_eq!(event.meaning_version, 1);
                events.push(event.payload);
            }
        }
    }
    events
}

#[tokio::test]
async fn mail_import_matches_the_last_deployed_store_copy_without_rewriting_rows() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        ..
    } = restore_a_fixture(&fixture_dir(), "mail-import-rows").await;
    let mut store = open_the_store(&state_dir, store_port).await;
    let pool = store.pool();
    jojobot_adapters::dolt::migrate::run(pool)
        .await
        .expect("current schema");
    jojobot_domain::memory::kinds::intern_declared(jojobot_domain::memory::kinds::SHIPPED);
    let writer = Writer::default();
    jojobot_adapters::testing::open_seam(&writer, pool).await;
    let reads = jojobot_adapters::follower::Follower::over(writer.clone()).reads();
    let known = reads.list_entities(None).await.expect("entity world");
    let former = reads
        .at(|state| state.former_handles())
        .expect("former handles");
    let legacy = DoltMailboxes::open(pool.clone(), Arc::new(MemoryOwners::new(reads)));
    let boxes = legacy.list_mailboxes().await.expect("old box counts");
    let messages = legacy.scan_messages().await.expect("old readable messages");
    assert!(!messages.is_empty(), "the deployed recording has mail");
    let before = rows(pool).await;
    let source_object = |raw: &str| {
        jojobot_domain::memory::entity_wearing(raw, &known)
            .or_else(|| {
                jojobot_domain::memory::resolve_handle(
                    &jojobot_domain::memory::EntityId(raw.into()),
                    &known,
                    &former,
                )
            })
            .and_then(|entity| entity.badge.clone())
            .map(jojobot_domain::log::ObjectId)
    };
    let mut object_senders = 0;
    let mut system_senders = 0;
    let mut unresolved_senders = 0;
    for row in &before.messages {
        match row["sender"].as_deref() {
            Some(raw) if source_object(raw).is_some() => object_senders += 1,
            Some("jojobot") => system_senders += 1,
            _ => unresolved_senders += 1,
        }
    }
    let unresolved_owners = before
        .boxes
        .iter()
        .filter(|row| row["owner"].as_deref().and_then(&source_object).is_none())
        .count();
    eprintln!(
        "mail import identity counts: object senders={object_senders}, system senders={system_senders}, unresolved senders={unresolved_senders}, unresolved owners={unresolved_owners}"
    );
    assert!(!mail_import_done(&writer, pool).await.expect("not imported"));
    let result = import_mail_once(&writer, pool, &known, &former, jiff::Timestamp::now())
        .await
        .expect("the recorded rows import");
    let events = imported_events(pool).await;
    assert_eq!(
        result,
        ImportOutcome::Done {
            events: events.len()
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                MailEvent::MessageImported(_) | MailEvent::UnreadableImported(_)
            ))
            .count(),
        before.messages.len(),
        "no stored message disappears"
    );
    let state = State::replay(&events).expect("stored events replay");
    let mut positions: Vec<_> = before
        .messages
        .iter()
        .map(|row| {
            (
                row["ordinal"].as_ref().unwrap().parse::<i64>().unwrap(),
                row["id"].as_deref().unwrap(),
            )
        })
        .collect();
    positions.sort();
    let imported: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageImported(row) => Some(row.posted.message.as_str()),
            MailEvent::UnreadableImported(row) => Some(row.card.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        imported,
        positions.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    );
    require_mail_import(&state).expect("the completed import activates mail");
    for held in boxes {
        let id = BoxId(held.name.as_str().into());
        let owner = known
            .iter()
            .find(|entity| entity.id == held.owner)
            .and_then(|entity| entity.badge.as_deref())
            .unwrap_or(held.owner.as_str());
        assert_eq!(state.box_of(&id).unwrap().1.0.as_str(), owner);
        let count = state.counts(&id).expect("every box survives");
        assert_eq!(
            (count.new, count.read, count.processed, count.superseded),
            (
                held.counts.new,
                held.counts.read,
                held.counts.processed,
                held.counts.superseded
            )
        );
        assert_eq!(count.quarantined + count.unreadable, held.quarantined.len());
        let mut expected: Vec<_> = messages
            .iter()
            .filter(|message| {
                message.mailbox == held.name
                    && matches!(
                        message.state,
                        jojobot_domain::mailbox::MessageState::New
                            | jojobot_domain::mailbox::MessageState::Read
                    )
            })
            .map(|message| {
                let ordinal = before
                    .messages
                    .iter()
                    .find(|row| row["id"].as_deref() == Some(message.id.as_str()))
                    .expect("a readable message has a source row")["ordinal"]
                    .as_ref()
                    .unwrap()
                    .parse::<i64>()
                    .unwrap();
                (message.sent_at, ordinal, message.id.as_str())
            })
            .collect();
        expected.sort();
        assert_eq!(
            state
                .unprocessed(&id)
                .map(|id| id.as_str())
                .collect::<Vec<_>>(),
            expected
                .into_iter()
                .map(|(_, _, id)| id)
                .collect::<Vec<_>>()
        );
    }
    for message in &messages {
        let posted = state
            .posted(&message.id)
            .expect("readable message survives");
        assert_eq!(state.served_state(&message.id), Some(message.state));
        assert_eq!(state.taken_by(&message.id), message.taken_by);
        assert_eq!(state.notes(&message.id), message.notes.as_deref());
        let sender = source_object(&message.sender)
            .map(Sender::Object)
            .or_else(|| (message.sender == "jojobot").then_some(Sender::Jojobot))
            .expect("the recorded readable sender resolves");
        assert_eq!(posted.sender, sender);
        assert_eq!(posted.body, message.body);
        assert_eq!(posted.subject, message.subject);
        assert_eq!(posted.sent_at, message.sent_at);
        assert_eq!(posted.in_reply_to, message.in_reply_to);
        assert_eq!(posted.supersedes, message.supersedes);
        assert_eq!(
            posted.sender_mail_waiting_at_send,
            message.sender_mail_waiting_at_send
        );
        assert_eq!(posted.posted_by_session, message.posted_by_session);
        let history = legacy
            .message_history(&message.id)
            .await
            .expect("old history");
        assert_eq!(state.history(&message.id).len(), history.len());
        for (held, old) in state.history(&message.id).iter().zip(history) {
            let to = match old.kind {
                jojobot_domain::mailbox::MessageEventKind::Read => {
                    jojobot_domain::log::mail::To::Read
                }
                jojobot_domain::mailbox::MessageEventKind::Processed => {
                    jojobot_domain::log::mail::To::Processed
                }
                jojobot_domain::mailbox::MessageEventKind::Quarantined => {
                    jojobot_domain::log::mail::To::Quarantined
                }
            };
            assert_eq!(held.to, to);
            assert_eq!(held.ordinal as usize, old.ordinal);
            assert_eq!(held.from, Some(old.prior_state));
            assert_eq!(
                held.by_box.as_deref(),
                old.by_box.as_ref().map(|name| name.as_str())
            );
            assert_eq!(held.reason, old.reason);
            assert_eq!(held.session, old.by_session);
            assert_eq!(held.at, old.at);
            assert_eq!(held.notes, old.notes);
        }
    }
    for row in &before.messages {
        if row["state"].as_deref() == Some("quarantined") {
            let id = jojobot_domain::mailbox::MessageId(row["id"].clone().unwrap());
            let held = state.set_aside(&id).expect("quarantine metadata survives");
            assert_eq!(Some(held.by.as_str()), row["quarantined_by"].as_deref());
            assert_eq!(
                Some(held.reason.as_str()),
                row["quarantine_reason"].as_deref()
            );
            assert_eq!(
                held.at,
                row["quarantined_at"].as_ref().map(|at| at.parse().unwrap())
            );
        }
    }
    for push in &before.pushes {
        let message = jojobot_domain::mailbox::MessageId(push["message_id"].clone().unwrap());
        let held = state.push_of(&message).expect("outbox row survives");
        assert_eq!(
            held.first_due,
            push["enqueued_at"].as_ref().unwrap().parse().unwrap()
        );
        assert_eq!(
            held.attempts,
            push["attempts"].as_ref().unwrap().parse::<u32>().unwrap()
                + u32::from(push["state"].as_deref() == Some("sent"))
        );
        if push["state"].as_deref() == Some("pending") {
            assert_eq!(
                held.due,
                Some(push["next_attempt_at"].as_ref().unwrap().parse().unwrap())
            );
            assert!(held.ended.is_none());
        } else if let Some(outcome) = match push["state"].as_deref() {
            Some("sent") => Some(PushEnd::Sent),
            Some("abandoned") => Some(PushEnd::Abandoned),
            _ => None,
        } {
            let finished_at = push["finished_at"]
                .as_ref()
                .expect("a terminal row records when it finished")
                .parse()
                .expect("the terminal moment parses");
            assert_eq!(held.ended, Some((outcome, finished_at)));
            assert!(held.due.is_none(), "a terminal push is no longer due");
        }
    }
    assert_eq!(rows(pool).await, before, "source tables stay unchanged");
    assert!(
        mail_import_done(&writer, pool)
            .await
            .expect("completion reads")
    );
    assert_eq!(
        import_mail_once(&writer, pool, &known, &former, jiff::Timestamp::now())
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
    assert_eq!(
        imported_events(pool).await,
        events,
        "the second import appends nothing"
    );
    drop(writer);
    store.stop().await;
    drop(scratch);
}
