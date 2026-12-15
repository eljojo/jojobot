//! Compare the mail import with rows the last deployed build actually wrote.
use super::*;
use jojobot_adapters::mail_import::{ImportOutcome, Rows, import_mail_once, mail_import_done};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::mail::{BoxId, MailEvent, PushEnd, Sender, State};
use sqlx::{Column, Row};

// This oracle owns its SQL. The importer's row reader supplies no expected value.
async fn rows(pool: &sqlx::MySqlPool) -> Rows {
    async fn read(
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        query: &'static str,
    ) -> Vec<jojobot_adapters::mail_import::RawRow> {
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
async fn recorded_behavior(mail: &jojobot_domain::log::mail::Mail, state: &State) {
    let oracle: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(&fixture_dir()).join("mail_behavior.json"))
            .expect("the deployed behavior oracle is beside the dump"),
    )
    .expect("the deployed behavior oracle is JSON");
    assert_eq!(oracle["version"], 1);
    let boxes = oracle["boxes"].as_array().expect("the oracle holds boxes");
    assert!(
        !boxes.is_empty(),
        "the deployed behavior oracle is not empty"
    );
    let live = mail
        .list_mailboxes()
        .await
        .expect("the imported boxes read");
    let mut observed = 0;
    for recorded in boxes {
        let name = recorded["name"].as_str().unwrap();
        let owner = recorded["owner"].as_str().unwrap();
        assert!(
            owner.starts_with("bot:"),
            "the behavior oracle must not read a person's box"
        );
        let held = live
            .iter()
            .find(|held| held.name.as_str() == name)
            .expect("the recorded box survives");
        assert_eq!(held.owner.as_str(), owner);
        for (key, actual) in [
            ("new", held.counts.new),
            ("read", held.counts.read),
            ("processed", held.counts.processed),
            ("superseded", held.counts.superseded),
            ("total", held.counts.total()),
        ] {
            assert_eq!(
                actual as u64,
                recorded["counts"][key].as_u64().unwrap_or(0),
                "{name}.{key}"
            );
        }
        let aside: std::collections::BTreeSet<_> =
            held.quarantined.iter().map(|id| id.as_str()).collect();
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
        let order: Vec<_> = state
            .unprocessed(&BoxId(name.into()))
            .map(|id| id.as_str())
            .collect();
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
            let actual = mail
                .message_by_id(&id)
                .await
                .expect("the imported message lookup answers");
            let expected = &recorded["message"];
            if expected["status"] == "blocked" {
                assert!(actual.is_none(), "a set-aside card cannot become readable");
                assert!(
                    state.set_aside(&id).is_some()
                        || state.unreadable().any(|held| held.card == id),
                    "a set-aside card cannot disappear"
                );
                continue;
            }
            let actual =
                serde_json::to_value(actual.expect("a deployed readable message stays readable"))
                    .unwrap();
            for key in ["id", "state", "taken_by", "notes"] {
                assert!(
                    expected.get(key).is_some(),
                    "the deployed oracle must hold {key}: {expected}"
                );
                assert_eq!(actual[key], expected[key], "{id}: {key}");
            }
            for key in [
                "mailbox",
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
            let actual = mail
                .message_history(&id)
                .await
                .expect("the imported history reads");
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
                    (
                        "box",
                        actual.by_box.as_ref().map(|name| name.as_str().to_string()),
                    ),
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
    let former = reads
        .at(|state| state.former_handles())
        .expect("former handles");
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
        let id = BoxId(name.into());
        let owner = held["owner"].as_deref().unwrap();
        assert_eq!(
            state.box_of(&id).unwrap().1,
            &source_object(owner).expect("a recorded owner resolves")
        );
        let count = state.counts(&id).expect("every box survives");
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
            let stored_state = row["state"]
                .as_deref()
                .and_then(jojobot_domain::mailbox::MessageState::from_token);
            let replaced = stored_state == Some(jojobot_domain::mailbox::MessageState::New)
                && before.messages.iter().any(|other| {
                    other["supersedes"].as_deref() == Some(card)
                        && other["state"].as_deref() != Some("quarantined")
                        && other["sender"].as_deref().and_then(&sender_of).is_some()
                });
            let class = match (readable, stored_state, replaced) {
                (true, Some(jojobot_domain::mailbox::MessageState::New), false) => 0,
                (true, Some(jojobot_domain::mailbox::MessageState::Read), _) => 1,
                (true, Some(jojobot_domain::mailbox::MessageState::Processed), _) => 2,
                (true, Some(jojobot_domain::mailbox::MessageState::New), true) => 3,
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
        assert_eq!(
            [
                count.new,
                count.read,
                count.processed,
                count.superseded,
                count.quarantined + count.unreadable
            ],
            counts,
            "{name}: row counts"
        );
        order.sort();
        assert_eq!(
            state
                .unprocessed(&id)
                .map(|id| id.as_str())
                .collect::<Vec<_>>(),
            order.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>()
        );
    }
    for row in &before.messages {
        let id = jojobot_domain::mailbox::MessageId(row["id"].clone().unwrap());
        let Some(posted) = state.posted(&id) else {
            let held = state
                .unreadable()
                .find(|held| held.card == id)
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
                jojobot_domain::memory::mention::resolved(&kinds, text, &known)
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
        assert_eq!(state.notes(&id), expected_notes.as_deref());
        assert_eq!(
            state.taken_by(&id).map(|by| by.as_token()),
            row["taken_by"].as_deref()
        );
        let old: Vec<_> = before
            .history
            .iter()
            .filter(|event| event["message_id"].as_deref() == Some(id.as_str()))
            .collect();
        assert_eq!(state.history(&id).len(), old.len());
        for (held, old) in state.history(&id).iter().zip(old) {
            let kind = match held.to {
                jojobot_domain::log::mail::To::Read => "read",
                jojobot_domain::log::mail::To::Processed => "processed",
                jojobot_domain::log::mail::To::Quarantined => "quarantined",
            };
            assert_eq!(Some(kind), old["kind"].as_deref());
            assert_eq!(
                held.ordinal as u64,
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
            assert_eq!(held.by_box.as_deref(), old["by_box"].as_deref());
            assert_eq!(held.notes, old["notes"]);
            assert_eq!(held.reason, old["reason"]);
        }
    }
    let mail = jojobot_domain::log::mail::Mail::over_log(
        writer.family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    recorded_behavior(&mail, &state).await;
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
            let expected: Vec<_> = before
                .history
                .iter()
                .filter(|event| event["message_id"].as_deref() == Some(id.as_str()))
                .map(|event| jojobot_domain::mailbox::MessageEvent {
                    ordinal: event["ordinal"].as_ref().unwrap().parse().unwrap(),
                    kind: jojobot_domain::mailbox::MessageEventKind::from_token(
                        event["kind"].as_deref().unwrap(),
                    )
                    .expect("the recorded history kind is known"),
                    at: event["at"].as_ref().unwrap().parse().unwrap(),
                    by_session: event["by_session"].clone(),
                    by_box: event["by_box"]
                        .clone()
                        .map(jojobot_domain::mailbox::MailboxName),
                    prior_state: jojobot_domain::mailbox::MessageState::from_token(
                        event["prior_state"].as_deref().unwrap_or("new"),
                    )
                    .expect("the recorded prior state is known"),
                    notes: event["notes"].clone(),
                    reason: event["reason"].clone(),
                })
                .collect();
            assert!(!expected.is_empty(), "the quarantined history was recorded");
            assert_eq!(
                mail.message_history(&id)
                    .await
                    .expect("the quarantined message retains its history"),
                expected,
                "{id}: retained history"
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
    let failed = before
        .messages
        .iter()
        .find(|row| row["subject"].as_deref() == Some("alpha push expires"))
        .unwrap();
    let id = jojobot_domain::mailbox::MessageId(failed["id"].clone().unwrap());
    let pending = state
        .push_of(&id)
        .expect("the failed control survives import");
    assert!(pending.ended.is_none() && pending.attempts > 0);
    let policy = jojobot_domain::push::Policy {
        window: Duration::from_secs(120),
        ..Default::default()
    };
    let at = pending
        .first_due
        .checked_add(Duration::from_secs(121))
        .unwrap();
    assert!(matches!(
        mail.push_start(&id, at, &policy).await.unwrap(),
        Some(jojobot_domain::log::mail::PushStart::Over(
            PushEnd::Abandoned
        ))
    ));
    drop(writer);
    store.stop().await;
    drop(scratch);
}
