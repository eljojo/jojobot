//! **This build's log against the old tables of the same store.** Release 9.3.6 moved
//! mail and runs into the log and left the tables as they were, so the tables are the
//! oracle: every message and every run of a row is in the log. The comparisons read the
//! part of the log that the move wrote, which ends at each family's finishing event.
//! What a later start of either release posts is not in the tables.
use super::*;
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::mail::{Due, Letter, MailEvent, Post, PushEnd, Sender, State};
use jojobot_domain::log::sessions as family;
use jojobot_domain::mailbox::{MessageEventKind, MessageState, StateCounts, box_name};
use jojobot_domain::memory::testing::resolve_handle;
use jojobot_domain::memory::{EntityId, mention};
use jojobot_domain::session::RetiredBy;
use jojobot_domain::testing::SaysNo;
use sqlx::{Column, Row};
use std::collections::BTreeMap;

type RawRow = BTreeMap<String, Option<String>>;

/// The state an old row names.
fn state_named(word: &str) -> Option<MessageState> {
    let states = [
        MessageState::New,
        MessageState::Read,
        MessageState::Processed,
    ];
    states.into_iter().find(|state| state.as_token() == word)
}

/// The change an old history row names.
fn change_named(word: &str) -> Option<MessageEventKind> {
    let changes = [
        MessageEventKind::Read,
        MessageEventKind::Processed,
        MessageEventKind::Quarantined,
    ];
    changes.into_iter().find(|change| change.as_token() == word)
}

/// The mail tables as the store holds them.
#[derive(Debug, PartialEq)]
struct Rows {
    mail_mentions_settled: bool,
    boxes: Vec<RawRow>,
    messages: Vec<RawRow>,
    history: Vec<RawRow>,
    pushes: Vec<RawRow>,
    attempts: Vec<RawRow>,
}

/// Every event of one family, up to and with the one that finished the move.
async fn moved<P: jojobot_adapters::codec::FamilyEvent>(
    pool: &sqlx::MySqlPool,
    finished: fn(&P) -> bool,
) -> Vec<P> {
    let (events, found) = logged(pool, finished).await;
    assert!(found, "the log holds no finishing event for this family");
    events
}

/// The events of one family in log order, up to and with the first one `last` names,
/// and whether there was such an event.
async fn logged<P: jojobot_adapters::codec::FamilyEvent>(
    pool: &sqlx::MySqlPool,
    last: fn(&P) -> bool,
) -> (Vec<P>, bool) {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("stored batches read");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in jojobot_adapters::testing::stored_members(&payload) {
            if let Some(event) = jojobot_adapters::codec::decode_own::<P>(&bytes)
                .expect("an event of the family decodes")
            {
                let ends = last(&event.payload);
                events.push(event.payload);
                if ends {
                    return (events, true);
                }
            }
        }
    }
    (events, false)
}

/// The mail answers of a release that keeps its mail in the log: the whole log is
/// what it wrote.
pub(super) async fn the_log_gives_the_recorded_mail_answers(pool: &sqlx::MySqlPool, fixture: &str) {
    jojobot_domain::memory::kinds::intern_declared(jojobot_domain::memory::kinds::SHIPPED);

    let writer = jojobot_adapters::testing::writer_over(pool).await;
    let events: Vec<MailEvent> = logged(pool, |_| false).await.0;
    let state = replayed(&events);
    let reads = writer.clone().reads();
    recorded_behavior(&reads, &state, fixture);
    drop(reads);
    writer.drain().await;
}

/// The mail these events make.
fn replayed(events: &[MailEvent]) -> State {
    let mut state = State::default();
    for event in events {
        state
            .apply_in_run(event, None)
            .expect("the log's mail events replay");
    }
    state
}

/// The mail left for one owner that is not finished, in the order a delivery hands it over.
fn unfinished<'a>(state: &'a State, owner: &'a ObjectId) -> Vec<&'a str> {
    let open = |letter: &&Letter| {
        state
            .state_of(letter)
            .is_some_and(|held| held.is_unprocessed())
    };
    let letters = state.to([owner]).into_iter().filter(open);
    letters
        .map(|letter| letter.posted.message.as_str())
        .collect()
}

async fn moved_mail(pool: &sqlx::MySqlPool) -> Vec<MailEvent> {
    moved(pool, |event| {
        matches!(event, MailEvent::MailImportCompleted)
    })
    .await
}

/// What release 9.3.6 kept in the place of the key of a run that had none.
const KEY_VOID: &str = "void";

/// What a wrap code that was already hashed began with there.
const WRAP_HASH_PREFIX: &str = "wh-";

async fn moved_sessions(pool: &sqlx::MySqlPool) -> Vec<family::SessionEvent> {
    moved(pool, |event| {
        matches!(event, family::SessionEvent::SessionsImportCompleted)
    })
    .await
}

/// The runs the log holds, after every start.
pub(super) async fn logged_runs(pool: &sqlx::MySqlPool) -> family::State {
    let events = moved_sessions(pool).await;
    super::log_store::replayed(&events)
}

/// Compare the log of a store that release 9.3.6 has started over with its tables.
/// `recorded` names the recording whose mail answers the store must still give.
pub(super) async fn the_log_holds_every_row(pool: &sqlx::MySqlPool, recorded: Option<&str>) {
    jojobot_domain::memory::kinds::intern_declared(jojobot_domain::memory::kinds::SHIPPED);

    let writer = jojobot_adapters::testing::writer_over(pool).await;
    compare_mail(pool, &writer, recorded).await;
    compare_sessions(pool, &writer).await;
    writer.drain().await;
}

// The comparison owns its SQL.
async fn rows(pool: &sqlx::MySqlPool) -> Rows {
    async fn read(tx: &mut sqlx::Transaction<'_, sqlx::MySql>, query: &'static str) -> Vec<RawRow> {
        sqlx::query(query)
            .fetch_all(&mut **tx)
            .await
            .expect("the legacy oracle reads")
            .iter()
            .map(|row| {
                row.columns()
                    .iter()
                    .map(|column| {
                        (
                            column.name().to_owned(),
                            row.try_get::<Option<String>, _>(column.name())
                                .expect("the oracle cell reads"),
                        )
                    })
                    .collect()
            })
            .collect()
    }
    let mut tx = pool.begin().await.expect("read transaction");
    let rows = Rows {
        mail_mentions_settled: read(&mut tx, "SELECT name FROM store_pass")
            .await
            .iter()
            .any(|row| row["name"].as_deref() == Some("mail mentions")),
        boxes: read(&mut tx, "SELECT name, owner FROM mailbox ORDER BY name").await,
        messages: read(&mut tx, "SELECT m.id, m.mailbox, CAST(m.ordinal AS CHAR) AS ordinal, m.body, m.subject, m.sender, m.sent_at, m.state, m.notes, m.in_reply_to, m.supersedes, CAST(m.sender_mail_waiting_at_send AS CHAR) AS sender_mail_waiting_at_send, m.posted_by_session, m.quarantined_by, m.quarantined_at, m.quarantine_reason, d.taken_by FROM message m LEFT JOIN message_delivery d ON d.message_id = m.id ORDER BY m.ordinal, m.id").await,
        history: read(&mut tx, "SELECT message_id, CAST(ordinal AS CHAR) AS ordinal, kind, at, by_session, by_box, prior_state, notes, reason FROM message_event ORDER BY message_id, ordinal").await,
        pushes: read(&mut tx, "SELECT message_id, state, enqueued_at, CAST(attempts AS CHAR) AS attempts, next_attempt_at, finished_at FROM push_outbox ORDER BY message_id").await,
        attempts: read(&mut tx, "SELECT message_id, CAST(ordinal AS CHAR) AS ordinal, attempted_at, outcome, next_attempt_at FROM push_attempt ORDER BY message_id, ordinal").await,
    };
    tx.rollback().await.expect("read transaction closes");
    rows
}

/// The recorder reads bot boxes through the deployed surface. Person boxes use only SQL.
fn recorded_behavior(reads: &jojobot_domain::log::claims::Reads, state: &State, fixture: &str) {
    reads.mail(|live| recorded_answers_hold(live, state, fixture));
}

fn recorded_answers_hold(live: Post<'_>, state: &State, fixture: &str) {
    let oracle: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(fixture).join("mail_behavior.json"))
            .expect("the deployed behavior oracle is beside the dump"),
    )
    .expect("the deployed behavior oracle is JSON");
    assert_eq!(oracle["version"], 1);
    let boxes = oracle["boxes"].as_array().expect("the oracle holds boxes");
    assert!(
        !boxes.is_empty(),
        "the deployed behavior oracle is not empty"
    );
    let mut observed = 0;
    for recorded in boxes {
        let name = recorded["name"].as_str().unwrap();
        let owner = recorded["owner"].as_str().unwrap();
        assert!(
            owner.starts_with("bot:"),
            "the behavior oracle must not read a person's box"
        );
        let holder = live
            .claims
            .wearer_of(owner)
            .expect("the owner of a recorded box survives");
        assert_eq!(box_name(&EntityId(owner.into())), name);
        // The counts of the events read, so release notes a later start posts to the
        // owner are outside them.
        let mut counts = StateCounts::default();
        for held in state
            .to([holder])
            .into_iter()
            .filter_map(|letter| state.state_of(letter))
        {
            match held {
                MessageState::New => counts.new += 1,
                MessageState::Read => counts.read += 1,
                MessageState::Processed => counts.processed += 1,
                MessageState::Superseded => counts.superseded += 1,
            }
        }
        for (key, actual) in [
            ("new", counts.new),
            ("read", counts.read),
            ("processed", counts.processed),
            ("superseded", counts.superseded),
            (
                "total",
                counts.new + counts.read + counts.processed + counts.superseded,
            ),
        ] {
            assert_eq!(
                actual as u64,
                recorded["counts"][key].as_u64().unwrap_or(0),
                "{name}.{key}"
            );
        }
        let letters = live.mail.to([holder]).into_iter();
        let set_aside = letters.filter(|letter| live.mail.state_of(letter).is_none());
        let aside: std::collections::BTreeSet<_> = set_aside
            .map(|letter| letter.posted.message.as_str())
            .chain(
                live.mail
                    .unreadable_of(holder)
                    .map(|held| held.card.as_str()),
            )
            .collect();
        let expected: std::collections::BTreeSet<_> = recorded["quarantined"]["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert_eq!(aside, expected);
        assert_eq!(
            aside.len() as u64,
            recorded["quarantined"]["count"].as_u64().unwrap()
        );
        let order = unfinished(state, holder);
        let expected: Vec<_> = recorded["delivery_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert_eq!(order, expected, "{name}: deployed delivery order");
        for recorded in recorded["messages"].as_array().unwrap() {
            observed += 1;
            let id = jojobot_domain::mailbox::MessageId(recorded["id"].as_str().unwrap().into());
            let letter = live.mail.letter(&id);
            let actual = letter.and_then(|letter| live.message(letter));
            let expected = &recorded["message"];
            if expected["status"] == "blocked" {
                assert!(actual.is_none(), "a set-aside card cannot become readable");
                assert!(
                    state
                        .letter(&id)
                        .is_some_and(|letter| letter.aside.is_some())
                        || state.unreadable(&id).is_some(),
                    "a set-aside card cannot disappear"
                );
                continue;
            }
            let actual = actual.expect("a deployed readable message stays readable");
            if let Some(mailbox) = expected.get("mailbox") {
                assert_eq!(
                    &serde_json::json!(box_name(&actual.to)),
                    mailbox,
                    "{id}: mailbox"
                );
            }
            let actual = serde_json::to_value(actual).unwrap();
            for key in ["id", "state", "taken_by", "notes"] {
                assert!(
                    expected.get(key).is_some(),
                    "the deployed oracle must hold {key}: {expected}"
                );
                assert_eq!(actual[key], expected[key], "{id}: {key}");
            }
            for key in [
                "body",
                "subject",
                "sender",
                "sent_at",
                "in_reply_to",
                "supersedes",
                "superseded_by",
                "sender_mail_waiting_at_send",
                "posted_by_session",
            ] {
                if let Some(expected) = expected.get(key) {
                    assert_eq!(&actual[key], expected, "{id}: {key}");
                }
            }
            let actual = live.history(letter.expect("it was served above"));
            let expected = recorded["history"]["history"]["events"]
                .as_array()
                .expect("the deployed history is readable");
            assert_eq!(actual.len(), expected.len(), "{id}: history length");
            for (actual, expected) in actual.iter().zip(expected) {
                assert_eq!(actual.ordinal as u64, expected["nth"].as_u64().unwrap());
                assert_eq!(actual.kind.as_token(), expected["kind"].as_str().unwrap());
                assert_eq!(actual.at.to_string(), expected["at"].as_str().unwrap());
                assert_eq!(
                    actual.prior_state.as_token(),
                    expected["prior_state"].as_str().unwrap()
                );
                for (key, value) in [
                    ("run", actual.by_session.clone()),
                    ("box", Some(actual.by_box.clone())),
                    ("notes", actual.notes.clone()),
                    ("reason", actual.reason.clone()),
                ] {
                    assert_eq!(
                        serde_json::to_value(value).unwrap(),
                        expected
                            .get(key)
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                        "{id}: history {key}"
                    );
                }
            }
        }
    }
    assert!(
        observed >= 5,
        "the recording holds the explicit read, processed and replacement controls"
    );
}

/// Every message of the tables with its state, history, order and pushes, and the
/// answers the old release recorded over it when a recording is named.
async fn compare_mail(pool: &sqlx::MySqlPool, writer: &Writer, recorded: Option<&str>) {
    let reads = writer.clone().reads();
    let known = reads.list_entities(None);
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
    let former = reads.lent(|state| state.former_handles());
    let before = rows(pool).await;
    assert!(
        !before.messages.is_empty(),
        "the deployed recording has mail"
    );
    for outcome in ["sent", "pending"] {
        assert!(
            before
                .pushes
                .iter()
                .any(|row| row["state"].as_deref() == Some(outcome)),
            "the deployed recording requires a {outcome} push"
        );
    }
    let source_object = |raw: &str| {
        known
            .iter()
            .find(|row| row.badge.as_deref() == Some(raw))
            .or_else(|| {
                jojobot_domain::memory::testing::resolve_handle(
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
    let events = moved_mail(pool).await;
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
    let state = replayed(&events);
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
    assert!(
        state.import_completed(),
        "the completed import activates mail"
    );
    let sender_of = |raw: &str| {
        source_object(raw)
            .map(Sender::Object)
            .or_else(|| {
                raw.strip_prefix("app/")
                    .and_then(|name| jojobot_domain::app::AppId::parse(name).ok())
                    .map(Sender::App)
            })
            .or_else(|| (raw == "jojobot").then_some(Sender::Jojobot))
    };
    for held in &before.boxes {
        let name = held["name"].as_deref().unwrap();
        let owner = source_object(held["owner"].as_deref().unwrap());
        let owner = owner.expect("a recorded owner resolves");
        let opened = events.iter().find_map(|event| match event {
            MailEvent::MailboxCreated { box_id, owner } if box_id == name => Some(owner),
            _ => None,
        });
        assert_eq!(opened, Some(&owner), "{name}: whose it is");
        let mut count = [0usize; 5];
        for letter in state.to([&owner]) {
            count[match state.state_of(letter) {
                Some(MessageState::New) => 0,
                Some(MessageState::Read) => 1,
                Some(MessageState::Processed) => 2,
                Some(MessageState::Superseded) => 3,
                None => 4,
            }] += 1;
        }
        count[4] += state.unreadable_of(&owner).count();
        let messages: Vec<_> = before
            .messages
            .iter()
            .filter(|row| row["mailbox"].as_deref() == Some(name))
            .collect();
        let mut counts = [0usize; 5];
        let mut order = Vec::new();
        for row in messages {
            let card = row["id"].as_deref().unwrap();
            let readable = row["sender"].as_deref().and_then(&sender_of).is_some();
            let stored_state = row["state"].as_deref().and_then(state_named);
            let replaced = stored_state == Some(MessageState::New)
                && before.messages.iter().any(|other| {
                    other["supersedes"].as_deref() == Some(card)
                        && other["state"].as_deref() != Some("quarantined")
                        && other["sender"].as_deref().and_then(&sender_of).is_some()
                });
            let class = match (readable, stored_state, replaced) {
                (true, Some(MessageState::New), false) => 0,
                (true, Some(MessageState::Read), _) => 1,
                (true, Some(MessageState::Processed), _) => 2,
                (true, Some(MessageState::New), true) => 3,
                _ => 4,
            };
            counts[class] += 1;
            if class < 2 {
                order.push((
                    row["sent_at"]
                        .as_ref()
                        .unwrap()
                        .parse::<jiff::Timestamp>()
                        .unwrap(),
                    row["ordinal"].as_ref().unwrap().parse::<u64>().unwrap(),
                    card,
                ));
            }
        }
        assert_eq!(count, counts, "{name}: row counts");
        order.sort();
        assert_eq!(
            unfinished(&state, &owner),
            order.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>()
        );
    }
    for row in &before.messages {
        let id = jojobot_domain::mailbox::MessageId(row["id"].clone().unwrap());
        let Some(letter) = state.letter(&id) else {
            let held = state
                .unreadable(&id)
                .expect("an unreadable row is retained");
            let mut expected = row.clone();
            for (table, children) in [
                ("message_event", &before.history),
                ("push_outbox", &before.pushes),
                ("push_attempt", &before.attempts),
            ] {
                for (n, child) in children
                    .iter()
                    .filter(|child| child["message_id"].as_deref() == Some(id.as_str()))
                    .enumerate()
                {
                    for (key, value) in child {
                        expected.insert(format!("{table}[{n}].{key}"), value.clone());
                    }
                }
            }
            let actual: std::collections::BTreeMap<_, _> = held
                .raw
                .iter()
                .map(|cell| (cell.column.clone(), cell.value.clone()))
                .collect();
            assert_eq!(actual, expected);
            assert_eq!(held.raw.len(), expected.len(), "raw cells cannot collapse");
            continue;
        };
        let posted = &letter.posted;
        assert_eq!(
            posted.sender,
            sender_of(row["sender"].as_deref().unwrap()).expect("a readable sender resolves")
        );
        // Only an owed legacy pass repairs the three message text columns.
        // The independent deployed-surface oracle also compares the served text.
        let legacy_text = |text: &str| {
            if before.mail_mentions_settled {
                text.to_owned()
            } else {
                jojobot_domain::memory::mention::resolved(&kinds, text, known.as_slice())
                    .expect("the legacy mention kinds are loaded")
            }
        };
        let expected_body = row["body"].as_deref().map(legacy_text);
        assert_eq!(Some(&posted.body), expected_body.as_ref(), "{id}: body");
        assert_eq!(posted.subject, row["subject"].as_deref().map(legacy_text));
        assert_eq!(
            posted.sent_at,
            row["sent_at"]
                .as_ref()
                .unwrap()
                .parse::<jiff::Timestamp>()
                .unwrap()
        );
        assert_eq!(
            posted.in_reply_to.as_ref().map(|id| id.as_str()),
            row["in_reply_to"].as_deref()
        );
        assert_eq!(
            posted.supersedes.as_ref().map(|id| id.as_str()),
            row["supersedes"].as_deref()
        );
        assert_eq!(
            posted.sender_mail_waiting_at_send,
            row["sender_mail_waiting_at_send"]
                .as_deref()
                .map(|n| n.parse::<usize>().unwrap())
        );
        assert_eq!(posted.posted_by_session, row["posted_by_session"]);
        let expected_notes = row["notes"].as_deref().map(legacy_text);
        assert_eq!(letter.notes, expected_notes);
        assert_eq!(
            letter.taken_by.map(|by| by.as_token()),
            row["taken_by"].as_deref()
        );
        let old: Vec<_> = before
            .history
            .iter()
            .filter(|event| event["message_id"].as_deref() == Some(id.as_str()))
            .collect();
        assert_eq!(letter.steps.len(), old.len());
        for (at, (held, old)) in letter.steps.iter().zip(old).enumerate() {
            let kind = match held.to {
                jojobot_domain::log::mail::To::Read => "read",
                jojobot_domain::log::mail::To::Processed => "processed",
                jojobot_domain::log::mail::To::Quarantined => "quarantined",
            };
            assert_eq!(Some(kind), old["kind"].as_deref());
            assert_eq!(
                at as u64 + 1,
                old["ordinal"].as_ref().unwrap().parse::<u64>().unwrap()
            );
            assert_eq!(
                held.from.map(|from| from.as_token()),
                old["prior_state"].as_deref()
            );
            assert_eq!(
                held.at,
                old["at"]
                    .as_ref()
                    .unwrap()
                    .parse::<jiff::Timestamp>()
                    .unwrap()
            );
            assert_eq!(held.session, old["by_session"]);
            assert_eq!(held.notes, old["notes"]);
            assert_eq!(held.reason, old["reason"]);
        }
    }
    if let Some(fixture) = recorded {
        recorded_behavior(&reads, &state, fixture);
    }
    for row in &before.messages {
        if row["state"].as_deref() == Some("quarantined") {
            let id = jojobot_domain::mailbox::MessageId(row["id"].clone().unwrap());
            let letter = state.letter(&id).expect("a message set aside is kept");
            let refused = reads.mail(|post| post.named(&id).map(drop));
            let words = ["quarantined_by", "quarantine_reason"].map(|key| row[key].as_deref());
            let words = words.map(|word| word.expect("who set it aside, and why"));
            assert!(
                refused.says_no("QuarantinedOnPurpose", &words),
                "{refused:?}"
            );
            let decided = letter.steps.last().map(|step| step.at);
            assert_eq!(
                decided,
                row["quarantined_at"].as_ref().map(|at| at.parse().unwrap())
            );
            let expected: Vec<_> = before
                .history
                .iter()
                .filter(|event| event["message_id"].as_deref() == Some(id.as_str()))
                .map(|event| jojobot_domain::mailbox::MessageEvent {
                    ordinal: event["ordinal"].as_ref().unwrap().parse().unwrap(),
                    kind: change_named(event["kind"].as_deref().unwrap())
                        .expect("the recorded history kind is known"),
                    at: event["at"].as_ref().unwrap().parse().unwrap(),
                    by_session: event["by_session"].clone(),
                    by_box: event["by_box"]
                        .clone()
                        .expect("the recorded change names its box"),
                    prior_state: state_named(event["prior_state"].as_deref().unwrap_or("new"))
                        .expect("the recorded prior state is known"),
                    notes: event["notes"].clone(),
                    reason: event["reason"].clone(),
                })
                .collect();
            assert!(!expected.is_empty(), "the quarantined history was recorded");
            let kept = reads.mail(|post| post.mail.letter(&id).map(|letter| post.history(letter)));
            let kept = kept.expect("it is kept");
            assert_eq!(kept, expected, "{id}: retained history");
        }
    }
    for push in &before.pushes {
        let message = jojobot_domain::mailbox::MessageId(push["message_id"].clone().unwrap());
        let letter = state
            .letter(&message)
            .expect("the message of a push is kept");
        let held = letter.push.as_ref().expect("outbox row survives");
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
            assert!(held.ended.is_none() && held.attempts > 0);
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
}

/// A push the tables hold as pending is over once its window has passed.
pub(super) async fn a_pending_push_ends_after_its_window(pool: &sqlx::MySqlPool) {
    let writer = jojobot_adapters::testing::writer_over(pool).await;
    let reads = writer.clone().reads();
    let pending = rows(pool)
        .await
        .pushes
        .into_iter()
        .filter(|push| push["state"].as_deref() == Some("pending"))
        .collect::<Vec<_>>();
    assert!(!pending.is_empty(), "the recording holds a pending push");
    for push in pending {
        let message = jojobot_domain::mailbox::MessageId(push["message_id"].clone().unwrap());
        let first_due: jiff::Timestamp = push["enqueued_at"].as_ref().unwrap().parse().unwrap();
        let policy = jojobot_domain::push::Policy {
            window: Duration::from_secs(120),
            ..Default::default()
        };
        let at = first_due.checked_add(Duration::from_secs(121)).unwrap();
        let decided = reads.mail(|post| post.push_start(&message, at, &policy));
        let decided = decided.expect("the push is decided");
        assert!(
            matches!(decided.answer, Some(Due::Over(PushEnd::Abandoned))),
            "a push whose window has passed is given up on, not sent"
        );
        let over = |event: &MailEvent| {
            matches!(
                event,
                MailEvent::PushFinished {
                    outcome: PushEnd::Abandoned,
                    ..
                }
            )
        };
        assert!(decided.events.iter().any(over), "{:?}", decided.events);
    }
    drop(reads);
    writer.drain().await;
}

/// A recorded change: ordinal, kind, value, moment.
type OldChange = (
    usize,
    Option<String>,
    Option<String>,
    Option<jiff::Timestamp>,
);
/// A recorded wording: revision, text, moment moved, moment recorded.
type OldWording = (usize, String, Option<jiff::Timestamp>, jiff::Timestamp);

/// **A run of the old store, read straight from its tables**: the oracle the log is held to.
struct Old {
    card: String,
    sid: Option<String>,
    bot: String,
    agent: Option<String>,
    focus: String,
    started_at: jiff::Timestamp,
    state: String,
    timezone: Option<String>,
    started_on: Option<jiff::civil::Date>,
    stated_day: Option<jiff::civil::Date>,
    served_chars: u64,
    charter_told_at: Option<jiff::Timestamp>,
    /// Each entry as recorded, in order.
    entries: Vec<jojobot_domain::session::JournalEntry>,
    /// The hash of the key the run holds now, when it holds one.
    key_hash: Option<String>,
    /// The stored wrap window: its state word and its code or hash.
    window: Option<String>,
    /// The key the newest one replaced, why and when; when the run was taken; by which run.
    retired: Option<(String, String, jiff::Timestamp)>,
    taken_at: Option<jiff::Timestamp>,
    displaced_by: Option<String>,
    /// Each recorded change: ordinal, kind, value, moment.
    history: Vec<OldChange>,
    /// Each entry's wordings: revision, text, moment moved, moment recorded.
    wordings: BTreeMap<String, Vec<OldWording>>,
}

fn cell(row: &sqlx::mysql::MySqlRow, name: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(name).unwrap()
}

fn parsed<T: std::str::FromStr>(raw: Option<String>) -> Option<T>
where
    T::Err: std::fmt::Debug,
{
    raw.filter(|value| !value.is_empty())
        .map(|value| value.parse().unwrap())
}

async fn old_runs(pool: &sqlx::MySqlPool) -> Vec<Old> {
    let mut runs = Vec::new();
    for row in sqlx::query(
        "SELECT id, sid, key_hash, agent, bot, focus, started_at, state, timezone, started_on, \
         CAST(served_chars AS CHAR) AS served_chars, stated_day, charter_told_at, wrap_window, \
         retired_key_hash, retired_at, retired_by, taken_at, displaced_by FROM session ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    {
        let card = cell(&row, "id").unwrap();
        let entries = sqlx::query(
            "SELECT id, at, text, touched, beat, happened_on, closing_focus, \
             CAST(closing AS CHAR) AS closing FROM journal_entry WHERE session = ? ORDER BY ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|entry| jojobot_domain::session::JournalEntry {
            id: jojobot_domain::session::EntryId(cell(entry, "id").unwrap()),
            at: parsed(cell(entry, "at")).unwrap(),
            on: parsed(cell(entry, "happened_on")),
            text: cell(entry, "text").unwrap_or_default(),
            touched: parsed(cell(entry, "touched")),
            beat: cell(entry, "beat").filter(|beat| !beat.is_empty()),
            closing_focus: cell(entry, "closing_focus").filter(|focus| !focus.is_empty()),
            closing: cell(entry, "closing").as_deref() == Some("1"),
        })
        .collect();
        let mut history: Vec<OldChange> = sqlx::query(
            "SELECT CAST(ordinal AS CHAR) AS ordinal, written_at, changed, value \
             FROM session_write WHERE session = ? ORDER BY ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|change| {
            (
                parsed(cell(change, "ordinal")).unwrap(),
                cell(change, "changed").filter(|kind| !kind.is_empty()),
                cell(change, "value"),
                parsed(cell(change, "written_at")),
            )
        })
        .collect();
        // The ordinal is read as text, so the order is the number's.
        history.sort_by_key(|change| change.0);
        let mut wordings: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for wording in sqlx::query(
            "SELECT entry, CAST(ordinal AS CHAR) AS ordinal, text, touched, written_at \
             FROM journal_entry_write WHERE session = ? ORDER BY entry, ordinal",
        )
        .bind(&card)
        .fetch_all(pool)
        .await
        .unwrap()
        {
            wordings
                .entry(cell(&wording, "entry").unwrap())
                .or_default()
                .push((
                    parsed(cell(&wording, "ordinal")).unwrap(),
                    cell(&wording, "text").unwrap_or_default(),
                    parsed(cell(&wording, "touched")),
                    parsed(cell(&wording, "written_at")).unwrap(),
                ));
        }
        for held in wordings.values_mut() {
            held.sort_by_key(|wording: &OldWording| wording.0);
        }
        let retired = match (
            cell(&row, "retired_key_hash").filter(|hash| !hash.is_empty()),
            cell(&row, "retired_by"),
            parsed(cell(&row, "retired_at")),
        ) {
            (Some(hash), Some(by), Some(at)) => Some((hash, by, at)),
            _ => None,
        };
        runs.push(Old {
            key_hash: cell(&row, "key_hash").filter(|hash| !hash.is_empty() && hash != KEY_VOID),
            window: cell(&row, "wrap_window").filter(|window| !window.is_empty()),
            retired,
            taken_at: parsed(cell(&row, "taken_at")),
            displaced_by: cell(&row, "displaced_by").filter(|run| !run.is_empty()),
            history,
            wordings,
            sid: cell(&row, "sid"),
            bot: cell(&row, "bot").unwrap(),
            agent: cell(&row, "agent").filter(|agent| !agent.is_empty()),
            focus: cell(&row, "focus").unwrap_or_default(),
            started_at: parsed(cell(&row, "started_at")).unwrap(),
            state: cell(&row, "state").unwrap(),
            timezone: cell(&row, "timezone").filter(|zone| !zone.is_empty()),
            started_on: parsed(cell(&row, "started_on")),
            stated_day: parsed(cell(&row, "stated_day")),
            served_chars: parsed(cell(&row, "served_chars")).unwrap_or(0),
            charter_told_at: parsed(cell(&row, "charter_told_at")),
            card,
            entries,
        });
    }
    runs
}

/// Every count of calls by bot, day, verb and how the call ended, as the deployed store keeps it.
async fn old_calls(
    pool: &sqlx::MySqlPool,
) -> Vec<(
    String,
    jiff::civil::Date,
    String,
    String,
    String,
    String,
    u64,
)> {
    sqlx::query(
        "SELECT bot_key, day, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls \
         FROM tool_call_count",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|row| {
        (
            cell(row, "bot_key").unwrap_or_default(),
            parsed(cell(row, "day")).unwrap(),
            cell(row, "verb").unwrap(),
            cell(row, "outcome").unwrap(),
            cell(row, "fix_by").unwrap_or_default(),
            cell(row, "code").unwrap_or_default(),
            parsed(cell(row, "calls")).unwrap(),
        )
    })
    .collect()
}

/// Every count of a run's calls by verb and how the call ended, by the run's name.
async fn old_run_calls(
    pool: &sqlx::MySqlPool,
) -> BTreeMap<(String, String, jojobot_domain::usage::CallOutcome), u64> {
    let mut counts = BTreeMap::new();
    for row in sqlx::query(
        "SELECT run, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls FROM run_call_count",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    {
        let outcome = jojobot_domain::usage::CallOutcome::from_tokens(
            &cell(&row, "outcome").unwrap(),
            &cell(&row, "fix_by").unwrap_or_default(),
            &cell(&row, "code").unwrap_or_default(),
        )
        .unwrap();
        let total = counts
            .entry((
                cell(&row, "run").unwrap(),
                cell(&row, "verb").unwrap(),
                outcome,
            ))
            .or_insert(0u64);
        *total += parsed::<u64>(cell(&row, "calls")).unwrap();
    }
    counts
}

/// What each run served on each day, by its card.
async fn old_served(pool: &sqlx::MySqlPool) -> BTreeMap<(String, jiff::civil::Date), u64> {
    sqlx::query("SELECT session, day, CAST(chars AS CHAR) AS chars FROM served_day")
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                (
                    cell(row, "session").unwrap(),
                    parsed(cell(row, "day")).unwrap(),
                ),
                parsed(cell(row, "chars")).unwrap(),
            )
        })
        .collect()
}

/// Every run of the tables with its entries, wordings, changes and key trail, and
/// every call count and served count.
async fn compare_sessions(pool: &sqlx::MySqlPool, writer: &Writer) {
    let reads = writer.clone().reads();
    let known = reads.list_entities(None);
    let kinds = reads.kind_set();
    let former = reads.lent(|state| state.former_handles());
    let before = old_runs(pool).await;
    assert!(
        !before.is_empty(),
        "the deployed recording must contain sessions"
    );
    let calls = old_calls(pool).await;
    let served = old_served(pool).await;
    let run_calls = old_run_calls(pool).await;
    assert!(
        before.iter().any(|old| old.stated_day.is_some()),
        "a recorded run holds a stated day, so this comparison is not empty"
    );
    let imported_events = moved_sessions(pool).await;
    let state = super::log_store::replayed(&imported_events);
    assert_eq!(state.all().len(), before.len());
    // The State answers by a key, and the tables hold the hash of one.
    let opened: BTreeMap<String, String> = serde_json::from_value(
        serde_json::to_value(&state).expect("the State encodes")["verifiers"].clone(),
    )
    .expect("the runs by the hashes of their keys");
    let object = |raw: &str| {
        jojobot_domain::log::ObjectId(
            known
                .iter()
                .find(|row| row.badge.as_deref() == Some(raw))
                .or_else(|| resolve_handle(&EntityId(raw.into()), &known, &former))
                .unwrap()
                .badge
                .clone()
                .unwrap(),
        )
    };
    for old in &before {
        let new = state.written(&old.card).unwrap();
        assert_eq!(new.card.0, old.card);
        assert_eq!(new.bot, object(&old.bot));
        // The one difference allowed: a run that takes writes and holds no key is
        // closed by the move.
        let open_window = old
            .window
            .as_deref()
            .is_some_and(|window| window.starts_with("open "));
        let writable =
            old.state.trim() == "active" || (old.state.trim() == "wrapped" && open_window);
        let closed = writable && old.key_hash.is_none();
        let expected_state = if closed && old.state.trim() == "active" {
            "abandoned"
        } else {
            old.state.trim()
        };
        assert_eq!(new.state.as_token(), expected_state, "{}", old.card);
        assert_eq!(new.agent, old.agent);
        assert_eq!(
            new.focus,
            mention::resolved(&kinds, old.focus.trim(), known.as_slice()).unwrap()
        );
        assert_eq!(new.started_at, old.started_at);
        assert_eq!(new.timezone, old.timezone);
        assert_eq!(new.started_on, old.started_on);
        assert_eq!(new.stated_day, old.stated_day);
        assert_eq!(new.served, old.served_chars);
        assert_eq!(new.charter_told, old.charter_told_at);
        assert_eq!(&new.run.0, old.sid.as_ref().unwrap_or(&old.card));
        let mut expected = old.entries.clone();
        for entry in &mut expected {
            entry.text = mention::resolved(&kinds, &entry.text, known.as_slice()).unwrap();
        }
        let entries: Vec<_> = new.entries.iter().map(|entry| entry.said.clone()).collect();
        assert_eq!(entries, expected, "{}", old.card);
        let key = new.key.as_ref().map(|key| key.as_str().to_string());
        assert_eq!(key, old.key_hash, "{}", old.card);
        let retired = old.retired.iter().map(|(hash, ..)| hash);
        for hash in old.key_hash.iter().chain(retired) {
            assert_eq!(opened.get(hash), Some(&new.run.0), "{}", old.card);
        }
        let window = |window: &family::Window| match window {
            family::Window::Closed => None,
            family::Window::Offered(verifier) => Some(("offered", verifier.as_str().to_string())),
            family::Window::Open(verifier) => Some(("open", verifier.as_str().to_string())),
        };
        let stored_window = old.window.as_deref().map(|stored| {
            let (state, code) = stored.split_once(' ').unwrap();
            let hash = code
                .strip_prefix(WRAP_HASH_PREFIX)
                .map(str::to_owned)
                .unwrap_or_else(|| jojobot_domain::session::hash_key(code));
            (if state == "open" { "open" } else { "offered" }, hash)
        });
        let expected_window = if closed { None } else { stored_window };
        assert_eq!(window(&new.window), expected_window, "{}", old.card);
        assert_eq!(
            new.ended.map(|(by, at)| {
                let word = match by {
                    RetiredBy::Resumed => "resumed",
                    RetiredBy::Wrapped => "wrapped",
                };
                (word.to_string(), at)
            }),
            old.retired.clone().map(|(_, by, at)| (by, at)),
            "{}",
            old.card
        );
        assert_eq!(new.taken_at, old.taken_at, "{}", old.card);
        assert_eq!(
            new.displaced_by.as_ref().map(|run| run.0.clone()),
            old.displaced_by,
            "{}",
            old.card
        );
        let changes = new.changes.iter().cloned();
        let history: Vec<_> = changes
            .map(|change| {
                (
                    change.ordinal,
                    change.changed.map(|kind| kind.as_token().to_string()),
                    change.value,
                    change.written_at,
                )
            })
            .collect();
        assert_eq!(history, old.history, "{}", old.card);
        for (entry, held) in &old.wordings {
            let id = jojobot_domain::session::EntryId(entry.clone());
            let wordings = new.entry(&id).unwrap().wordings();
            let wordings: Vec<_> = wordings
                .map(|wording| (wording.text, wording.touched, wording.written_at))
                .collect();
            // A wording is numbered by its place, so the number of its row is not compared.
            let held = held.iter().cloned();
            let held: Vec<_> = held
                .map(|(_, text, touched, at)| (text, touched, at))
                .collect();
            assert_eq!(wordings, held, "{} {entry}", old.card);
        }
    }
    // **The newest wrapped run each agent hosted**, read off the recorded runs: an agent
    // hosts a run it is the agent of, now or in a recorded change, and a run wrapped at its
    // closing entry, else at its last beat.
    let mut newest: BTreeMap<String, (jiff::Timestamp, String)> = BTreeMap::new();
    for old in before.iter().filter(|old| old.state.trim() == "wrapped") {
        let closing = old
            .entries
            .iter()
            .rev()
            .find(|entry| entry.closing)
            .or_else(|| {
                old.entries
                    .iter()
                    .rev()
                    .find(|entry| entry.closing_focus.is_some())
            });
        let wrapped = closing.map_or_else(
            || {
                old.entries
                    .iter()
                    .map(|entry| {
                        entry
                            .touched
                            .map_or(entry.at, |touched| touched.max(entry.at))
                    })
                    .max()
                    .unwrap_or(old.started_at)
            },
            |entry| entry.at,
        );
        let hosts = old.agent.iter().cloned().chain(
            old.history
                .iter()
                .filter(|change| change.1.as_deref() == Some("agent"))
                .filter_map(|change| change.2.clone()),
        );
        for agent in hosts {
            let held = newest.entry(agent).or_insert((wrapped, old.card.clone()));
            if (wrapped, &old.card) > (held.0, &held.1) {
                *held = (wrapped, old.card.clone());
            }
        }
    }
    for (agent, (_, card)) in &newest {
        assert_eq!(
            state
                .all()
                .into_iter()
                .filter(
                    |run| run.state == jojobot_domain::session::SessionState::Wrapped
                        && run.was_run_by(agent)
                )
                .max_by_key(|run| (run.wrapped_at(), &run.card))
                .map(|run| run.card.0.clone()),
            Some(card.clone()),
            "{agent}"
        );
    }
    let mut actual_runs = BTreeMap::new();
    for name in run_calls
        .keys()
        .map(|(run, _, _)| run.clone())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let run = serde_json::to_value(state.written(&name).unwrap()).expect("a run encodes");
        let calls: Vec<((String, jojobot_domain::usage::CallOutcome), u64)> =
            serde_json::from_value(run["calls"].clone()).expect("the calls of a run");
        for ((verb, outcome), count) in calls {
            actual_runs.insert((name.clone(), verb, outcome), count);
        }
    }
    assert_eq!(actual_runs, run_calls);
    let mut expected_calls = BTreeMap::new();
    for (bot, day, verb, outcome, fix_by, code, count) in &calls {
        let key = (
            (!bot.is_empty()).then(|| object(bot)),
            *day,
            verb.clone(),
            jojobot_domain::usage::CallOutcome::from_tokens(outcome, fix_by, code).unwrap(),
        );
        let total = expected_calls.entry(key).or_insert(0u64);
        *total = total.checked_add(*count).unwrap();
    }
    let actual_calls: BTreeMap<_, _> = state
        .calls()
        .map(|(calls, count)| (calls.clone(), count))
        .collect();
    assert_eq!(actual_calls, expected_calls);
    let days = |run: &family::Run| {
        let card = run.card.0.clone();
        let days = run.served_on.clone().into_iter();
        days.map(move |(day, chars)| ((card.clone(), day), chars))
    };
    let actual_served: BTreeMap<_, _> = state.all().into_iter().flat_map(days).collect();
    assert_eq!(actual_served, served);
}
