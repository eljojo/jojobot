//! Read-only mapping of legacy mail rows into the mail event family.
//! Activation depends on the completion event, separately from serving mail.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::mail::{
    BoxId, Imported, ImportedState, ImportedStep, MailEvent, Posted, RawCell, Sender, State, To,
    Unreadable,
};
use jojobot_domain::mailbox::{MailboxName, MessageId, MessageState, TakenBy};
use jojobot_domain::memory::{Entity, EntityId, FormerHandle, mention, resolve_handle};
use sqlx::{Column, MySql, Row, Transaction};

mod activation;
pub use activation::{ImportOutcome, import_mail_once, mail_import_done};

/// Cells as stored, including NULL. Kept intact when a row cannot be mapped.
pub type RawRow = BTreeMap<String, Option<String>>;

/// One consistent read of the old tables. Numeric cells are decimal text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    /// The retired repair already judged the message text on this store.
    pub mail_mentions_settled: bool,
    pub boxes: Vec<RawRow>,
    pub messages: Vec<RawRow>,
    pub history: Vec<RawRow>,
    pub pushes: Vec<RawRow>,
    pub attempts: Vec<RawRow>,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("mail import could not reach the store: {0}")]
    Store(String),
    #[error("mail import cannot map a stored row: {0}")]
    Row(String),
    #[error("mail import commit outcome is unknown")]
    Indeterminate,
}

fn failed(error: impl std::fmt::Display) -> ImportError {
    ImportError::Store(error.to_string())
}
pub(crate) fn cell<'a>(row: &'a RawRow, key: &str) -> Option<&'a str> {
    row.get(key).and_then(|v| v.as_deref())
}
fn text(row: &RawRow, key: &str) -> Result<String, ImportError> {
    optional(row, key).ok_or_else(|| ImportError::Row(format!("missing {key}")))
}
fn stamp(row: &RawRow, key: &str) -> Result<Timestamp, ImportError> {
    text(row, key)?
        .parse()
        .map_err(|_| ImportError::Row(format!("invalid {key}")))
}
pub(crate) fn optional(row: &RawRow, key: &str) -> Option<String> {
    cell(row, key).map(str::to_owned)
}

/// Read within the import writer transaction, without repairing the source tables.
pub async fn read_rows(tx: &mut Transaction<'_, MySql>) -> Result<Rows, ImportError> {
    let tables: BTreeSet<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE()",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(failed)?
    .into_iter()
    .collect();
    async fn read(
        tx: &mut Transaction<'_, MySql>,
        tables: &BTreeSet<String>,
        table: &str,
        query: &'static str,
    ) -> Result<Vec<RawRow>, ImportError> {
        if !tables.contains(table) {
            return Ok(Vec::new());
        }
        sqlx::query(query)
            .fetch_all(&mut **tx)
            .await
            .map_err(failed)?
            .iter()
            .map(|row| {
                row.columns()
                    .iter()
                    .map(|column| {
                        Ok((
                            column.name().to_owned(),
                            row.try_get::<Option<String>, _>(column.name())
                                .map_err(failed)?,
                        ))
                    })
                    .collect()
            })
            .collect()
    }
    let mail_mentions_settled = read(tx, &tables, "store_pass", "SELECT name FROM store_pass")
        .await?
        .iter()
        .any(|row| cell(row, "name") == Some("mail mentions"));
    Ok(Rows {
        mail_mentions_settled,
        boxes: read(tx, &tables, "mailbox", "SELECT name, owner FROM mailbox ORDER BY name").await?,
        messages: read(tx, &tables, "message", "SELECT m.id, m.mailbox, CAST(m.ordinal AS CHAR) AS ordinal, m.body, m.subject, m.sender, m.sent_at, m.state, m.notes, m.in_reply_to, m.supersedes, CAST(m.sender_mail_waiting_at_send AS CHAR) AS sender_mail_waiting_at_send, m.posted_by_session, m.quarantined_by, m.quarantined_at, m.quarantine_reason, d.taken_by FROM message m LEFT JOIN message_delivery d ON d.message_id = m.id ORDER BY m.ordinal, m.id").await?,
        history: read(tx, &tables, "message_event", "SELECT message_id, CAST(ordinal AS CHAR) AS ordinal, kind, at, by_session, by_box, prior_state, notes, reason FROM message_event ORDER BY message_id, ordinal").await?,
        pushes: read(tx, &tables, "push_outbox", "SELECT message_id, state, enqueued_at, CAST(attempts AS CHAR) AS attempts, next_attempt_at, finished_at FROM push_outbox ORDER BY message_id").await?,
        attempts: read(tx, &tables, "push_attempt", "SELECT message_id, CAST(ordinal AS CHAR) AS ordinal, attempted_at, outcome, next_attempt_at FROM push_attempt ORDER BY message_id, ordinal").await?,
    })
}

fn repaired(value: &str, known: &[Entity], settled: bool) -> Result<String, ImportError> {
    if settled {
        return Ok(value.to_owned());
    }
    let kinds = jojobot_domain::memory::kinds::KindSet::new(
        known
            .iter()
            .map(|entity| {
                (
                    entity.id.kind_token().to_string(),
                    jojobot_domain::memory::types::Origin::Declared,
                )
            })
            .collect(),
    );
    mention::resolved(&kinds, value, known)
        .map_err(|_| ImportError::Row("mention kinds are not loaded".into()))
}
fn repaired_optional(
    row: &RawRow,
    key: &str,
    known: &[Entity],
    settled: bool,
) -> Result<Option<String>, ImportError> {
    cell(row, key)
        .map(|v| repaired(v, known, settled))
        .transpose()
}

/// The rows of one old table under the value each holds in one column, in the order read.
pub(crate) type Grouped<'a> = BTreeMap<&'a str, Vec<&'a RawRow>>;

/// An import asks for the children of every row it maps, so each table is read through once.
pub(crate) fn grouped<'a>(rows: &'a [RawRow], column: &str) -> Grouped<'a> {
    let mut held = Grouped::new();
    for row in rows {
        if let Some(owner) = cell(row, column) {
            held.entry(owner).or_default().push(row);
        }
    }
    held
}

pub(crate) fn rows_of<'a>(held: &Grouped<'a>, id: &str) -> impl Iterator<Item = &'a RawRow> {
    held.get(id).into_iter().flatten().copied()
}

fn ordered<'a>(held: &Grouped<'a>, id: &str) -> Result<Vec<&'a RawRow>, ImportError> {
    let mut rows = rows_of(held, id)
        .map(|row| {
            let ordinal = text(row, "ordinal")?
                .parse::<i64>()
                .map_err(|_| ImportError::Row("invalid history ordinal".into()))?;
            Ok((ordinal, row))
        })
        .collect::<Result<Vec<_>, ImportError>>()?;
    rows.sort_by_key(|(ordinal, _)| *ordinal);
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

fn children(rows: &Rows) -> [(&'static str, Grouped<'_>); 3] {
    [
        ("message_event", &rows.history),
        ("push_outbox", &rows.pushes),
        ("push_attempt", &rows.attempts),
    ]
    .map(|(table, rows)| (table, grouped(rows, "message_id")))
}

fn raw_card(tables: &[(&str, Grouped<'_>)], message: &RawRow, id: &str) -> Vec<RawCell> {
    let mut raw: Vec<_> = message
        .iter()
        .map(|(column, value)| RawCell {
            column: column.clone(),
            value: value.clone(),
        })
        .collect();
    // Child ordinals may themselves be unreadable. Keep source row positions
    // apart from their stored ordinals so neither duplicate nor NULL cells vanish.
    for (table, children) in tables {
        for (index, child) in rows_of(children, id).enumerate() {
            raw.extend(child.iter().map(|(column, value)| RawCell {
                column: format!("{table}[{index}].{column}"),
                value: value.clone(),
            }));
        }
    }
    raw
}

fn object_id(raw: &str, known: &[Entity], former: &[FormerHandle]) -> Option<ObjectId> {
    known
        .iter()
        .find(|entity| entity.badge.as_deref() == Some(raw))
        .or_else(|| resolve_handle(&EntityId(raw.into()), known, former))
        .and_then(|entity| entity.badge.clone())
        .map(ObjectId)
}

fn push_events(tried: &Grouped<'_>, row: &RawRow) -> Result<Vec<MailEvent>, ImportError> {
    use jojobot_domain::log::mail::{PushEnd, PushOutcome};
    let message = MessageId(text(row, "message_id")?);
    let attempts = text(row, "attempts")?
        .parse::<u32>()
        .map_err(|_| ImportError::Row("invalid push attempts".into()))?;
    let history = ordered(tried, message.as_str())?;
    let failures = history
        .iter()
        .filter(|held| cell(held, "outcome") == Some("failed"))
        .count() as u32;
    let mut attempt = attempts
        .checked_sub(failures)
        .ok_or_else(|| ImportError::Row("push history exceeds its failure count".into()))?;
    let mut events = vec![MailEvent::PushQueued {
        message: message.clone(),
        due_at: stamp(row, "enqueued_at")?,
    }];
    if attempts > 0 && failures == 0 {
        // Older outbox rows can hold a count from before attempt history was kept.
        events.push(MailEvent::PushAttempted {
            message: message.clone(),
            attempt: attempts,
            outcome: PushOutcome::Failed,
            at: stamp(row, "enqueued_at")?,
            next_due: Some(stamp(row, "next_attempt_at")?),
        });
    }
    let mut terminal = false;
    // Recording starts at ordinal one even when earlier failures have no history.
    for (index, held) in history.into_iter().enumerate() {
        if terminal {
            return Err(ImportError::Row(
                "push history continues after its terminal row".into(),
            ));
        }
        attempt = attempt
            .checked_add(1)
            .ok_or_else(|| ImportError::Row("push ordinal overflow".into()))?;
        if cell(held, "ordinal").and_then(|value| value.parse::<usize>().ok()) != Some(index + 1) {
            return Err(ImportError::Row(
                "push history ordinals are not consecutive".into(),
            ));
        }
        let at = stamp(held, "attempted_at")?;
        match cell(held, "outcome") {
            Some("failed") => events.push(MailEvent::PushAttempted {
                message: message.clone(),
                attempt,
                outcome: PushOutcome::Failed,
                at,
                next_due: Some(stamp(held, "next_attempt_at")?),
            }),
            Some(outcome @ ("sent" | "abandoned")) => {
                if attempt
                    != attempts
                        .checked_add(1)
                        .ok_or_else(|| ImportError::Row("push ordinal overflow".into()))?
                    || cell(row, "state") != Some(outcome)
                    || at != stamp(row, "finished_at")?
                {
                    return Err(ImportError::Row(
                        "terminal push row differs from its outbox".into(),
                    ));
                }
                if outcome == "sent" {
                    events.push(MailEvent::PushAttempted {
                        message: message.clone(),
                        attempt,
                        outcome: PushOutcome::Sent,
                        at,
                        next_due: None,
                    });
                }
                events.push(MailEvent::PushFinished {
                    message: message.clone(),
                    outcome: if outcome == "sent" {
                        PushEnd::Sent
                    } else {
                        PushEnd::Abandoned
                    },
                    at,
                });
                terminal = true;
            }
            _ => return Err(ImportError::Row("unknown push outcome".into())),
        }
    }
    match cell(row, "state") {
        Some("pending") if !terminal => {}
        Some("sent" | "abandoned") if terminal => {}
        Some("sent" | "abandoned") => {
            let at = stamp(row, "finished_at")?;
            if cell(row, "state") == Some("sent") {
                events.push(MailEvent::PushAttempted {
                    message: message.clone(),
                    attempt: attempts
                        .checked_add(1)
                        .ok_or_else(|| ImportError::Row("push ordinal overflow".into()))?,
                    outcome: PushOutcome::Sent,
                    at,
                    next_due: None,
                });
            }
            events.push(MailEvent::PushFinished {
                message,
                outcome: if cell(row, "state") == Some("sent") {
                    PushEnd::Sent
                } else {
                    PushEnd::Abandoned
                },
                at,
            });
        }
        _ => return Err(ImportError::Row("unknown push state".into())),
    }
    Ok(events)
}

/// Map in stored ordinal order. No synthetic transitions are added for messages.
pub fn map_rows(
    rows: &Rows,
    known: &[Entity],
    former: &[FormerHandle],
) -> Result<Vec<MailEvent>, ImportError> {
    let mut events = Vec::new();
    let mut owners = BTreeMap::new();
    let unresolved: Vec<_> = rows
        .boxes
        .iter()
        .filter(|row| {
            cell(row, "owner")
                .and_then(|owner| object_id(owner, known, former))
                .is_none()
        })
        .map(|row| cell(row, "name").unwrap_or("<missing>"))
        .collect();
    if !unresolved.is_empty() {
        return Err(ImportError::Row(format!(
            "unresolved owners for boxes: {}",
            unresolved.join(", ")
        )));
    }
    for row in &rows.boxes {
        let name = text(row, "name")?;
        let owner = object_id(&text(row, "owner")?, known, former).expect("owners resolved above");
        owners.insert(name.clone(), owner.clone());
        events.push(MailEvent::MailboxCreated {
            box_id: BoxId(name.clone()),
            name: MailboxName(name),
            owner,
        });
    }
    let mut messages = rows
        .messages
        .iter()
        .map(|row| {
            let order = cell(row, "ordinal").and_then(|value| value.parse::<i64>().ok());
            Ok((order, text(row, "id")?, row))
        })
        .collect::<Result<Vec<_>, ImportError>>()?;
    messages.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let parents: BTreeMap<_, _> = messages
        .iter()
        .map(|(_, id, row)| (id.clone(), optional(row, "in_reply_to")))
        .collect();
    for row in rows.history.iter().chain(rows.pushes.iter()) {
        if !parents.contains_key(&text(row, "message_id")?) {
            return Err(ImportError::Row("a mail child row has no message".into()));
        }
    }
    let children = children(rows);
    let [(_, steps), (_, outbox), (_, tried)] = &children;
    for row in &rows.attempts {
        if !outbox.contains_key(text(row, "message_id")?.as_str()) {
            return Err(ImportError::Row("a push attempt has no outbox row".into()));
        }
    }
    let mut pushes = Vec::new();
    for (order, id, row) in messages {
        let mapped = (|| {
            order.ok_or_else(|| ImportError::Row("invalid message ordinal".into()))?;
            let name = text(row, "mailbox")?;
            let state = match cell(row, "state").and_then(MessageState::from_token) {
                Some(MessageState::New) => ImportedState::New,
                Some(MessageState::Read) => ImportedState::Read,
                Some(MessageState::Processed) => ImportedState::Processed,
                None if cell(row, "state") == Some("quarantined") => ImportedState::Quarantined {
                    by: text(row, "quarantined_by")?,
                    reason: text(row, "quarantine_reason")?,
                    at: cell(row, "quarantined_at")
                        .map(|_| stamp(row, "quarantined_at"))
                        .transpose()?,
                },
                _ => return Err(ImportError::Row("unknown message state".into())),
            };
            let mut root = id.clone();
            let mut seen = BTreeSet::new();
            while let Some(Some(parent)) = parents.get(&root) {
                if !seen.insert(root.clone()) {
                    return Err(ImportError::Row("cyclic reply chain".into()));
                }
                root = parent.clone();
            }
            let sender = text(row, "sender")?;
            let sender = object_id(&sender, known, former)
                .map(Sender::Object)
                .or_else(|| {
                    sender
                        .strip_prefix("app/")
                        .and_then(|name| jojobot_domain::app::AppId::parse(name).ok())
                        .map(Sender::App)
                })
                .or_else(|| (sender == "jojobot").then_some(Sender::Jojobot))
                .ok_or_else(|| ImportError::Row("unresolved sender".into()))?;
            let history = ordered(steps, &id)?
                .into_iter()
                .map(|h| {
                    Ok(ImportedStep {
                        ordinal: text(h, "ordinal")?
                            .parse()
                            .map_err(|_| ImportError::Row("invalid history ordinal".into()))?,
                        from: cell(h, "prior_state")
                            .map(|value| {
                                MessageState::from_token(value).ok_or_else(|| {
                                    ImportError::Row("unknown history prior state".into())
                                })
                            })
                            .transpose()?,
                        to: match cell(h, "kind") {
                            Some("read") => To::Read,
                            Some("processed") => To::Processed,
                            Some("quarantined") => To::Quarantined,
                            _ => return Err(ImportError::Row("unknown history kind".into())),
                        },
                        notes: optional(h, "notes"),
                        by_box: optional(h, "by_box"),
                        reason: optional(h, "reason"),
                        session: optional(h, "by_session"),
                        at: stamp(h, "at")?,
                    })
                })
                .collect::<Result<Vec<_>, ImportError>>()?;
            let mut push = Vec::new();
            for held in rows_of(outbox, &id) {
                push.extend(push_events(tried, held)?);
            }
            Ok((
                Imported {
                    posted: Posted {
                        message: MessageId(id.clone()),
                        box_id: BoxId(name.clone()),
                        sender,
                        recipient: owners
                            .get(&name)
                            .cloned()
                            .ok_or_else(|| ImportError::Row("message has no box".into()))?,
                        subject: repaired_optional(
                            row,
                            "subject",
                            known,
                            rows.mail_mentions_settled,
                        )?,
                        body: repaired(&text(row, "body")?, known, rows.mail_mentions_settled)?,
                        in_reply_to: optional(row, "in_reply_to").map(MessageId),
                        thread_root: MessageId(root),
                        supersedes: optional(row, "supersedes").map(MessageId),
                        sent_at: stamp(row, "sent_at")?,
                        sender_mail_waiting_at_send: cell(row, "sender_mail_waiting_at_send")
                            .map(|v| {
                                v.parse::<usize>()
                                    .map_err(|_| ImportError::Row("invalid sender count".into()))
                            })
                            .transpose()?,
                        posted_by_session: optional(row, "posted_by_session"),
                    },
                    state,
                    taken_by: cell(row, "taken_by").and_then(TakenBy::of_token),
                    notes: repaired_optional(row, "notes", known, rows.mail_mentions_settled)?,
                    history,
                },
                push,
            ))
        })();
        events.push(match mapped {
            Ok((mapped, push)) => {
                pushes.extend(push);
                MailEvent::MessageImported(Box::new(mapped))
            }
            Err(error) => MailEvent::UnreadableImported(Box::new(Unreadable {
                raw: raw_card(&children, row, &id),
                card: MessageId(id),
                box_id: cell(row, "mailbox")
                    .filter(|name| owners.contains_key(*name))
                    .map(|name| BoxId(name.into())),
                why: error.to_string(),
            })),
        });
    }
    events.extend(pushes);
    events.push(MailEvent::MailImportCompleted);
    State::replay(&events).map_err(|e| ImportError::Row(e.to_string()))?;
    Ok(events)
}

#[cfg(test)]
mod tests;
