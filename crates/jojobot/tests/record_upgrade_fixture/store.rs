//! **What the recorder reads from the deployed build's store.** A release before
//! 9.3.6 keeps mail in tables, and 9.3.6 keeps it in the event log. Each read asks
//! the tables first, and reads the log where they hold no message.
use std::collections::BTreeMap;

use jojobot_domain::log::mail::{MailEvent, PushEnd};

/// Whether the store has the table. A store that 9.3.6 created has no old table.
pub(super) async fn has_table(pool: &sqlx::MySqlPool, table: &str) -> bool {
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_name = ?",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .expect("the store's tables read");
    tables > 0
}

async fn keeps_mail_in_rows(pool: &sqlx::MySqlPool) -> bool {
    if !has_table(pool, "message").await {
        return false;
    }
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM message")
        .fetch_one(pool)
        .await
        .expect("the message rows count");
    rows > 0
}

async fn logged_mail(pool: &sqlx::MySqlPool) -> Vec<MailEvent> {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the event log reads");
    payloads
        .iter()
        .flat_map(|payload| jojobot_adapters::testing::stored_members(payload))
        .filter_map(|member| {
            jojobot_adapters::family_codec::decode_own::<MailEvent>(&member)
                .expect("a mail event of the log decodes")
                .map(|event| event.payload)
        })
        .collect()
}

/// Each push of a message with one of these subjects: subject, state and attempts,
/// in the words of the `push_outbox` table.
pub(super) async fn pushes(
    pool: &sqlx::MySqlPool,
    subjects: [&str; 2],
) -> Vec<(String, String, i32)> {
    if keeps_mail_in_rows(pool).await {
        return sqlx::query_as(
            "SELECT m.subject, p.state, p.attempts FROM push_outbox p \
             JOIN message m ON m.id = p.message_id \
             WHERE m.subject IN (?, ?) ORDER BY m.subject",
        )
        .bind(subjects[0])
        .bind(subjects[1])
        .fetch_all(pool)
        .await
        .expect("push controls are read without changing the store");
    }
    logged_pushes(&logged_mail(pool).await, subjects)
}

fn logged_pushes(events: &[MailEvent], subjects: [&str; 2]) -> Vec<(String, String, i32)> {
    let mut posted = BTreeMap::new();
    let mut pushes: BTreeMap<String, (String, i32)> = BTreeMap::new();
    for event in events {
        match event {
            MailEvent::MessagePosted(message) => {
                if let Some(subject) = &message.subject
                    && subjects.contains(&subject.as_str())
                {
                    posted.insert(message.message.clone(), subject.clone());
                }
            }
            MailEvent::PushQueued { message, .. } => {
                if let Some(subject) = posted.get(message) {
                    pushes.insert(subject.clone(), ("pending".into(), 0));
                }
            }
            MailEvent::PushAttempted { message, .. } => {
                if let Some(push) = posted
                    .get(message)
                    .and_then(|subject| pushes.get_mut(subject))
                {
                    push.1 += 1;
                }
            }
            MailEvent::PushFinished {
                message, outcome, ..
            } => {
                if let Some(push) = posted
                    .get(message)
                    .and_then(|subject| pushes.get_mut(subject))
                {
                    push.0 = match outcome {
                        PushEnd::Sent => "sent",
                        PushEnd::Abandoned => "abandoned",
                        PushEnd::Withdrawn => "withdrawn",
                    }
                    .into();
                }
            }
            _ => {}
        }
    }
    pushes
        .into_iter()
        .map(|(subject, (state, attempts))| (subject, state, attempts))
        .collect()
}

/// The ids of every message the box of this name holds, oldest first.
pub(super) async fn message_ids(pool: &sqlx::MySqlPool, mailbox: &str) -> Vec<String> {
    if keeps_mail_in_rows(pool).await {
        return sqlx::query_scalar("SELECT id FROM message WHERE mailbox = ? ORDER BY ordinal, id")
            .bind(mailbox)
            .fetch_all(pool)
            .await
            .expect("message inventory reads");
    }
    logged_message_ids(&logged_mail(pool).await, mailbox)
}

fn logged_message_ids(events: &[MailEvent], mailbox: &str) -> Vec<String> {
    let mut boxes = BTreeMap::new();
    let mut ids = Vec::new();
    for event in events {
        match event {
            MailEvent::MailboxCreated { box_id, name, .. } => {
                boxes.insert(box_id.clone(), name.as_str().to_string());
            }
            MailEvent::MailboxRepointed {
                from_owner: _,
                to_owner: _,
                box_id,
                name_after,
            } => {
                boxes.insert(box_id.clone(), name_after.as_str().to_string());
            }
            MailEvent::MessagePosted(message) => {
                ids.push((message.box_id.clone(), message.message.as_str().to_string()));
            }
            _ => {}
        }
    }
    ids.into_iter()
        .filter(|(held, _)| boxes.get(held).is_some_and(|name| name == mailbox))
        .map(|(_, id)| id)
        .collect()
}

#[test]
fn the_logs_mail_reads_as_the_tables_do() {
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::mail::{BoxId, Posted, PushOutcome, Sender};
    use jojobot_domain::mailbox::{MailboxName, MessageId};
    let at: jiff::Timestamp = "2026-01-01T00:00:00Z".parse().expect("a moment");
    let opened = |id: &str, name: &str| MailEvent::MailboxCreated {
        box_id: BoxId(id.into()),
        name: MailboxName(name.into()),
        owner: ObjectId("alpha".into()),
    };
    let posted = |id: &str, mailbox: &str, subject: &str| {
        MailEvent::MessagePosted(Box::new(Posted {
            message: MessageId(id.into()),
            box_id: BoxId(mailbox.into()),
            sender: Sender::Jojobot,
            recipient: ObjectId("alpha".into()),
            subject: Some(subject.into()),
            body: "alpha".into(),
            in_reply_to: None,
            thread_root: MessageId(id.into()),
            supersedes: None,
            sent_at: at,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        }))
    };
    let queued = |id: &str| MailEvent::PushQueued {
        message: MessageId(id.into()),
        due_at: at,
    };
    let events = [
        opened("b1", "alpha"),
        opened("b2", "beta"),
        posted("m2", "b1", "alpha"),
        queued("m2"),
        posted("m1", "b1", "beta"),
        queued("m1"),
        posted("m3", "b2", "gamma"),
        MailEvent::PushAttempted {
            message: MessageId("m2".into()),
            attempt: 1,
            outcome: PushOutcome::Failed,
            at,
            next_due: Some(at),
        },
        MailEvent::PushFinished {
            message: MessageId("m1".into()),
            outcome: PushEnd::Sent,
            at,
        },
    ];
    assert_eq!(
        logged_message_ids(&events, "alpha"),
        ["m2".to_string(), "m1".to_string()],
        "the box's own messages, in the order they were posted"
    );
    assert_eq!(
        logged_pushes(&events, ["alpha", "beta"]),
        [
            ("alpha".to_string(), "pending".to_string(), 1),
            ("beta".to_string(), "sent".to_string(), 0)
        ]
    );
}
