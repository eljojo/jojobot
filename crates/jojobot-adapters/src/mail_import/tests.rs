//! The cells have the shape of the message and message_event SELECTs.
use super::*;
use jojobot_domain::log::LogStore;

async fn known() -> Vec<Entity> {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    for handle in ["bot:alpha", "bot:beta"] {
        let id = EntityId(handle.into());
        let name = id.slug().to_string();
        world
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(id, name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    world.reads.list_entities(None).await.unwrap()
}

fn row(cells: &[(&str, &str)]) -> RawRow {
    cells
        .iter()
        .map(|(k, v)| (k.to_string(), Some(v.to_string())))
        .collect()
}
fn rows() -> Rows {
    Rows {
        boxes: vec![row(&[("name", "alpha"), ("owner", "bot:alpha")])],
        messages: vec![
            row(&[
                ("id", "m2"),
                ("mailbox", "alpha"),
                ("ordinal", "20"),
                ("body", "beta"),
                ("sender", "bot:beta"),
                ("sent_at", "2026-01-01T00:00:00Z"),
                ("state", "read"),
                ("taken_by", "posting"),
            ]),
            row(&[
                ("id", "m1"),
                ("mailbox", "alpha"),
                ("ordinal", "10"),
                ("body", "alpha"),
                ("sender", "bot:beta"),
                ("sent_at", "2026-01-02T00:00:00Z"),
                ("state", "new"),
            ]),
        ],
        history: vec![row(&[
            ("message_id", "m2"),
            ("ordinal", "1"),
            ("kind", "read"),
            ("at", "2026-01-03T00:00:00Z"),
            ("prior_state", "new"),
        ])],
        pushes: vec![row(&[
            ("message_id", "m1"),
            ("state", "pending"),
            ("enqueued_at", "2026-01-02T00:00:00Z"),
            ("attempts", "2"),
            ("next_attempt_at", "2026-01-04T00:00:00Z"),
        ])],
        ..Rows::default()
    }
}

#[tokio::test]
async fn mail_import_preserves_counts_delivery_order_taken_by_history_and_pending_pushes() {
    let rows = rows();
    let before = rows.clone();
    let events = map_rows(&rows, &known().await, &[]).unwrap();
    let state = State::replay(&events).unwrap();
    let imported: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            MailEvent::MessageImported(row) => Some(row.posted.message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(imported, ["m1", "m2"]);
    let box_id = BoxId("alpha".into());
    let counts = state.counts(&box_id).unwrap();
    assert_eq!((counts.new, counts.read, counts.processed), (1, 1, 0));
    assert_eq!(
        state
            .unprocessed(&box_id)
            .map(|id| id.as_str())
            .collect::<Vec<_>>(),
        ["m2", "m1"]
    );
    assert_eq!(
        state.taken_by(&MessageId("m2".into())),
        Some(TakenBy::Posting)
    );
    assert_eq!(state.history(&MessageId("m2".into())).len(), 1);
    assert_eq!(state.history(&MessageId("m2".into()))[0].to, To::Read);
    assert_eq!(state.history(&MessageId("m2".into()))[0].ordinal, 1);
    assert_eq!(
        state.history(&MessageId("m2".into()))[0].from,
        Some(MessageState::New)
    );
    assert_eq!(state.push_of(&MessageId("m1".into())).unwrap().attempts, 2);
    assert_eq!(
        state
            .due_pushes("2026-01-05T00:00:00Z".parse().unwrap())
            .count(),
        1
    );
    assert!(state.import_completed());
    assert_eq!(rows, before);
}

#[tokio::test]
async fn mail_import_keeps_unreadable_rows_counted_with_their_raw_cells() {
    let mut rows = rows();
    rows.messages[0].insert("state".into(), Some("damaged".into()));
    rows.messages[0].insert("subject".into(), None);
    let events = map_rows(&rows, &known().await, &[]).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                MailEvent::MessageImported(_) | MailEvent::UnreadableImported(_)
            ))
            .count(),
        rows.messages.len(),
        "an unreadable row must not disappear"
    );
    assert!(
        serde_json::to_string(&events)
            .unwrap()
            .contains("\"damaged\""),
        "the raw state token must survive"
    );
    let state = State::replay(&events).unwrap();
    assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 1);
    let card = state.unreadable().next().unwrap();
    assert_eq!(card.card.as_str(), "m2");
    let raw: RawRow = card
        .raw
        .iter()
        .map(|cell| (cell.column.clone(), cell.value.clone()))
        .collect();
    for (column, value) in &rows.messages[0] {
        assert_eq!(raw.get(column), Some(value));
    }
}

#[tokio::test]
async fn mail_import_repair_keeps_unreadable_history_cells() {
    let mut rows = rows();
    rows.history[0].insert("kind".into(), Some("damaged".into()));
    rows.history[0].insert("notes".into(), None);
    rows.history[0].insert("by_session".into(), Some("gamma".into()));
    let events = map_rows(&rows, &known().await, &[]).unwrap();
    let state = State::replay(&events).unwrap();
    let card = state.unreadable().next().unwrap();
    for (column, value) in &rows.history[0] {
        assert!(
            card.raw
                .iter()
                .any(|c| c.column == format!("message_event[0].{column}") && &c.value == value),
            "lost history cell {column}"
        );
    }
}

fn terminal_rows(outcome: &str) -> Rows {
    let mut rows = rows();
    rows.pushes[0].insert("state".into(), Some(outcome.into()));
    rows.pushes[0].insert("finished_at".into(), Some("2026-01-05T00:00:00Z".into()));
    for ordinal in ["1", "2"] {
        rows.attempts.push(row(&[
            ("message_id", "m1"),
            ("ordinal", ordinal),
            ("attempted_at", "2026-01-03T00:00:00Z"),
            ("outcome", "failed"),
            ("next_attempt_at", "2026-01-04T00:00:00Z"),
        ]));
    }
    rows.attempts.push(row(&[
        ("message_id", "m1"),
        ("ordinal", "3"),
        ("attempted_at", "2026-01-05T00:00:00Z"),
        ("outcome", outcome),
    ]));
    rows
}

#[tokio::test]
async fn mail_import_terminal_rows_keep_the_live_writer_shape_and_source_times() {
    use jojobot_domain::log::mail::{PushEnd, PushOutcome};
    for (outcome, ended, attempts) in [
        ("sent", PushEnd::Sent, 3),
        ("abandoned", PushEnd::Abandoned, 2),
    ] {
        let rows = terminal_rows(outcome);
        let events = map_rows(&rows, &known().await, &[]).unwrap();
        let state = State::replay(&events).unwrap();
        let held = state.push_of(&MessageId("m1".into())).unwrap();
        assert_eq!(held.attempts, attempts);
        assert_eq!(
            held.ended,
            Some((ended, "2026-01-05T00:00:00Z".parse().unwrap()))
        );
        assert!(held.due.is_none());
        let attempted: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                MailEvent::PushAttempted {
                    attempt,
                    outcome,
                    at,
                    ..
                } => Some((*attempt, *outcome, *at)),
                _ => None,
            })
            .collect();
        let failure_at = "2026-01-03T00:00:00Z".parse().unwrap();
        let mut expected = vec![
            (1, PushOutcome::Failed, failure_at),
            (2, PushOutcome::Failed, failure_at),
        ];
        if outcome == "sent" {
            expected.push((
                3,
                PushOutcome::Sent,
                "2026-01-05T00:00:00Z".parse().unwrap(),
            ));
        }
        assert_eq!(attempted, expected);
    }
}

#[tokio::test]
async fn mail_import_invalid_push_history_keeps_the_whole_unreadable_bundle() {
    use jojobot_domain::log::mail::PushOutcome;
    // Migration 0086 keeps earlier failures in the count without backfilling history.
    for ordinal in ["1", "2"] {
        let mut source = rows();
        source.pushes[0].insert("attempts".into(), Some("3".into()));
        source.attempts.push(row(&[
            ("message_id", "m1"),
            ("ordinal", ordinal),
            ("attempted_at", "2026-01-03T00:00:00Z"),
            ("outcome", "failed"),
            ("next_attempt_at", "2026-01-04T00:00:00Z"),
        ]));
        let events = map_rows(&source, &known().await, &[]).unwrap();
        let state = State::replay(&events).unwrap();
        let id = MessageId("m1".into());
        if ordinal == "1" {
            assert!(state.posted(&id).is_some());
            assert_eq!(state.unreadable().count(), 0);
            assert_eq!(state.push_of(&id).unwrap().attempts, 3);
            let attempted: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    MailEvent::PushAttempted {
                        attempt,
                        outcome,
                        at,
                        ..
                    } => Some((*attempt, *outcome, *at)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                attempted,
                [(
                    3,
                    PushOutcome::Failed,
                    "2026-01-03T00:00:00Z".parse().unwrap()
                )]
            );
        } else {
            let card = state.unreadable().next().unwrap();
            assert_eq!(card.card, id);
            assert!(card.raw.iter().any(|cell| {
                cell.column == "push_attempt[0].ordinal" && cell.value.as_deref() == Some("2")
            }));
            assert!(state.posted(&id).is_none());
            assert!(state.push_of(&id).is_none());
        }
        assert!(state.posted(&MessageId("m2".into())).is_some());
        assert!(state.import_completed());
    }
    for broken in ["gap", "duplicate", "unknown"] {
        let mut rows = terminal_rows("sent");
        match broken {
            "gap" => {
                rows.attempts[2].insert("ordinal".into(), Some("7".into()));
            }
            "duplicate" => {
                rows.attempts[1].insert("ordinal".into(), Some("1".into()));
            }
            _ => {
                rows.attempts[2].insert("outcome".into(), Some("damaged".into()));
            }
        }
        let state = State::replay(&map_rows(&rows, &known().await, &[]).unwrap()).unwrap();
        let card = state.unreadable().next().unwrap();
        assert_eq!(card.card.as_str(), "m1");
        assert_eq!(
            card.raw,
            raw_card(&children(&rows), &rows.messages[1], "m1")
        );
        assert!(state.push_of(&MessageId("m1".into())).is_none());
        assert!(state.posted(&MessageId("m2".into())).is_some());
        assert!(state.import_completed());
    }
}

#[tokio::test]
async fn mail_import_repair_keeps_invalid_message_ordinal_as_unreadable() {
    let mut rows = rows();
    rows.messages[0].insert("ordinal".into(), Some("damaged".into()));
    let events = map_rows(&rows, &known().await, &[]).unwrap();
    let state = State::replay(&events).unwrap();
    assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 1);
    assert!(
        state
            .unreadable()
            .next()
            .unwrap()
            .raw
            .iter()
            .any(|c| c.column == "ordinal" && c.value.as_deref() == Some("damaged"))
    );
}

#[tokio::test]
async fn mail_import_repair_keeps_unreadable_push_and_attempt_cells() {
    let mut rows = rows();
    rows.messages[1].insert("state".into(), Some("damaged".into()));
    rows.attempts.push(row(&[
        ("message_id", "m1"),
        ("ordinal", "1"),
        ("attempted_at", "2026-01-03T00:00:00Z"),
        ("outcome", "failed"),
        ("next_attempt_at", "2026-01-04T00:00:00Z"),
    ]));
    let events = map_rows(&rows, &known().await, &[]).unwrap();
    let state = State::replay(&events).unwrap();
    assert!(state.import_completed());
    let card = state.unreadable().next().unwrap();
    for (table, child) in [
        ("push_outbox", &rows.pushes[0]),
        ("push_attempt", &rows.attempts[0]),
    ] {
        for (column, value) in child {
            assert!(
                card.raw
                    .iter()
                    .any(|c| c.column == format!("{table}[0].{column}") && &c.value == value),
                "lost {table} {column}"
            );
        }
    }
    assert!(state.push_of(&MessageId("m1".into())).is_none());
}

#[tokio::test]
async fn mail_import_refuses_orphan_history_and_push_rows_instead_of_dropping_them() {
    let mut rows = rows();
    rows.history[0].insert("message_id".into(), Some("missing".into()));
    assert!(map_rows(&rows, &known().await, &[]).is_err());
    rows.history.clear();
    rows.pushes[0].insert("message_id".into(), Some("missing".into()));
    assert!(map_rows(&rows, &known().await, &[]).is_err());
    rows.pushes.clear();
    rows.attempts.push(row(&[("message_id", "missing")]));
    assert!(map_rows(&rows, &known().await, &[]).is_err());
}

#[tokio::test]
async fn mail_import_sender_resolves_badges_current_and_former_handles_and_the_system() {
    let known = known().await;
    let beta = known
        .iter()
        .find(|entity| entity.id.as_str() == "bot:beta")
        .unwrap();
    let badge = beta.badge.clone().unwrap();
    let former = vec![FormerHandle {
        former: EntityId("bot:gamma".into()),
        badge: badge.clone(),
        changed_at: "2026-01-01".parse().unwrap(),
    }];
    for (stored, expected) in [
        (badge.as_str(), Sender::Object(ObjectId(badge.clone()))),
        ("bot:beta", Sender::Object(ObjectId(badge.clone()))),
        ("bot:gamma", Sender::Object(ObjectId(badge.clone()))),
        ("jojobot", Sender::Jojobot),
    ] {
        let mut rows = rows();
        rows.messages[0].insert("sender".into(), Some(stored.into()));
        let state = State::replay(&map_rows(&rows, &known, &former).unwrap()).unwrap();
        assert_eq!(
            state.posted(&MessageId("m2".into())).unwrap().sender,
            expected
        );
    }
}

#[tokio::test]
async fn mail_import_unresolved_sender_keeps_raw_children_and_unresolved_owner_refuses() {
    let known = known().await;
    let mut rows = terminal_rows("sent");
    rows.messages[1].insert("sender".into(), Some("bot:gamma".into()));
    let state = State::replay(&map_rows(&rows, &known, &[]).unwrap()).unwrap();
    let card = state.unreadable().next().unwrap();
    assert_eq!(
        card.raw,
        raw_card(&children(&rows), &rows.messages[1], "m1")
    );
    assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 1);
    assert!(state.push_of(&MessageId("m1".into())).is_none());
    rows.boxes[0].insert("owner".into(), Some("bot:gamma".into()));
    let error = map_rows(&rows, &known, &[]).unwrap_err().to_string();
    assert!(error.contains("alpha"), "{error}");
}

#[tokio::test]
async fn mail_import_keeps_app_identity_and_retains_an_invalid_app_sender_raw() {
    let known = known().await;
    for (sender, valid) in [("app/springfield-ci", true), ("app/springfield_ci", false)] {
        let mut rows = rows();
        rows.messages[0].insert("sender".into(), Some(sender.into()));
        let state = State::replay(&map_rows(&rows, &known, &[]).unwrap()).unwrap();
        let id = MessageId("m2".into());
        if valid {
            let posted = state.posted(&id).expect("an app is a readable sender");
            assert_eq!(
                serde_json::to_value(&posted.sender).unwrap(),
                serde_json::json!({"App":"springfield-ci"})
            );
            assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 0);
        } else {
            assert!(state.posted(&id).is_none());
            let card = state.unreadable().find(|card| card.card == id).unwrap();
            assert_eq!(
                card.raw,
                raw_card(&children(&rows), &rows.messages[0], "m2")
            );
            assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 1);
        }
    }
}

#[tokio::test]
async fn mail_import_keeps_message_ids_that_differ_only_in_case_distinct() {
    let mut source = rows();
    source.messages[0].insert("id".into(), Some("M1".into()));
    source.history[0].insert("message_id".into(), Some("M1".into()));
    let state = State::replay(&map_rows(&source, &known().await, &[]).unwrap()).unwrap();
    let lower = MessageId("m1".into());
    let upper = MessageId("M1".into());
    assert_eq!(state.posted(&lower).unwrap().body, "alpha");
    assert_eq!(state.posted(&upper).unwrap().body, "beta");
    assert_eq!(
        state.served_state(&lower),
        Some(jojobot_domain::mailbox::MessageState::New)
    );
    assert_eq!(
        state.served_state(&upper),
        Some(jojobot_domain::mailbox::MessageState::Read)
    );
    assert_eq!(state.history(&lower).len(), 0);
    assert_eq!(state.history(&upper).len(), 1);
}

#[tokio::test]
async fn mail_import_keeps_a_read_message_with_a_null_delivery_taker_unknown() {
    let mut source = rows();
    source.messages[0].insert("taken_by".into(), None);
    let state = State::replay(&map_rows(&source, &known().await, &[]).unwrap()).unwrap();
    let id = MessageId("m2".into());
    assert_eq!(
        state.served_state(&id),
        Some(jojobot_domain::mailbox::MessageState::Read)
    );
    assert_eq!(state.taken_by(&id), None);
    assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().read, 1);
}

#[tokio::test]
async fn mail_import_legacy_state_tokens_keep_their_readable_states() {
    let known = known().await;
    for (token, expected) in [
        (" new", MessageState::New),
        (" read", MessageState::Read),
        (" processed", MessageState::Processed),
    ] {
        let mut source = rows();
        source.messages.retain(|row| cell(row, "id") == Some("m1"));
        source.messages[0].insert("state".into(), Some(token.into()));
        source.history.clear();
        source.pushes.clear();
        let state = State::replay(&map_rows(&source, &known, &[]).unwrap()).unwrap();
        let id = MessageId("m1".into());
        assert!(
            state.posted(&id).is_some(),
            "{token:?} was readable before import"
        );
        assert_eq!(state.served_state(&id), Some(expected), "{token:?}");
        assert_eq!(state.counts(&BoxId("alpha".into())).unwrap().unreadable, 0);
        assert_eq!(
            state
                .unprocessed(&BoxId("alpha".into()))
                .any(|held| held == &id),
            expected.is_unprocessed(),
            "{token:?}: delivery retains the legacy state"
        );
    }
}

#[tokio::test]
async fn mail_import_legacy_mention_pass_stays_settled() {
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::memory::{NewEntity, Override};

    for settled in [false, true] {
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
        let kinds = world.read_claims(|state| state.kind_set());
        let before = world.reads.list_entities(None).await.unwrap();
        let text = mention::resolved(&kinds, "@thing:gamma", &before).unwrap();
        assert_eq!(text, "@thing:gamma", "the old repair had no owner to bind");

        let pool = crate::testing::legacy_import_database(if settled {
            "mail_import_settled_mentions"
        } else {
            "mail_import_owed_mentions"
        })
        .await
        .unwrap();
        crate::dolt::migrate::run(&pool).await.unwrap();
        sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('alpha', 'bot:alpha')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO message (id, mailbox, ordinal, body, subject, sender, sent_at, state, notes) VALUES ('m1', 'alpha', 1, ?, ?, 'bot:beta', '2026-01-01T00:00:00Z', 'processed', ?)")
            .bind(&text).bind(&text).bind(&text).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO store_pass (name, finished_at) VALUES ('session mentions', '2026-01-02T00:00:00Z')")
            .execute(&pool).await.unwrap();
        if settled {
            sqlx::query("INSERT INTO store_pass (name, finished_at) VALUES ('mail mentions', '2026-01-02T00:00:00Z')")
                .execute(&pool).await.unwrap();
        }

        world
            .writes
            .add_entity(NewEntity::new(
                EntityId("thing:gamma".into()),
                "Gamma",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        let known = world.reads.list_entities(None).await.unwrap();
        let resolved = mention::resolved(&kinds, &text, &known).unwrap();
        assert_ne!(
            resolved, text,
            "the later owner makes a second repair observable"
        );
        let expected = if settled { &text } else { &resolved };
        let mut tx = pool.begin().await.unwrap();
        let source = read_rows(&mut tx).await.unwrap();
        tx.rollback().await.unwrap();
        let state = State::replay(&map_rows(&source, &known, &[]).unwrap()).unwrap();
        let id = MessageId("m1".into());
        let posted = state.posted(&id).unwrap();
        assert_eq!(&posted.body, expected, "settled={settled}: body");
        assert_eq!(
            posted.subject.as_deref(),
            Some(expected.as_str()),
            "settled={settled}: subject"
        );
        assert_eq!(
            state.notes(&id),
            Some(expected.as_str()),
            "settled={settled}: notes"
        );
        world
            .writes
            .rename_entity(
                &EntityId("thing:gamma".into()),
                &EntityId("thing:delta".into()),
                None,
                jiff::civil::date(2026, 1, 3),
                Override::none(),
                None,
            )
            .await
            .unwrap()
            .written()
            .unwrap();
        let renamed = world.reads.list_entities(None).await.unwrap();
        let served = mention::rendered(&kinds, &posted.body, &renamed);
        if settled {
            assert!(served.contains("@thing:gamma"), "{served}");
            assert!(!served.contains("@thing:delta"), "{served}");
        } else {
            assert_eq!(served, "@thing:delta");
        }
    }
}

async fn legacy_history_notes_stay_raw(settled: bool) {
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::memory::NewEntity;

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
    let kinds = world.read_claims(|state| state.kind_set());
    let before = world.reads.list_entities(None).await.unwrap();
    let notes = mention::resolved(&kinds, "@thing:gamma", &before).unwrap();
    assert_eq!(
        notes, "@thing:gamma",
        "the note was written before its target existed"
    );
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("thing:gamma".into()),
            "Gamma",
            "fixture",
        ))
        .await
        .unwrap()
        .written()
        .unwrap();
    let known = world.reads.list_entities(None).await.unwrap();
    let resolved = mention::resolved(&kinds, &notes, &known).unwrap();
    assert_ne!(
        resolved, notes,
        "resolving against today's entities changes the old note"
    );

    let mut source = rows();
    source.mail_mentions_settled = settled;
    source.messages[0].insert("state".into(), Some("processed".into()));
    source.messages[0].insert("notes".into(), Some(notes.clone()));
    source.history[0].insert("kind".into(), Some("processed".into()));
    source.history[0].insert("prior_state".into(), Some("read".into()));
    source.history[0].insert("notes".into(), Some(notes.clone()));
    let state = State::replay(&map_rows(&source, &known, &[]).unwrap()).unwrap();
    let id = MessageId("m2".into());
    let current = if settled { &notes } else { &resolved };
    assert_eq!(
        state.notes(&id),
        Some(current.as_str()),
        "settled={settled}: current notes"
    );
    assert_eq!(
        state.history(&id)[0].notes.as_deref(),
        Some(notes.as_str()),
        "settled={settled}: history notes stay as stored"
    );
}

#[tokio::test]
async fn mail_import_legacy_history_notes_stay_raw_without_a_marker() {
    legacy_history_notes_stay_raw(false).await;
}

#[tokio::test]
async fn mail_import_legacy_history_notes_stay_raw_with_a_marker() {
    legacy_history_notes_stay_raw(true).await;
}

async fn baseline_batches(
    writer: &crate::writer::Writer,
    pool: &sqlx::MySqlPool,
) -> Vec<jojobot_domain::log::SealedBatch> {
    writer
        .shared_log(pool)
        .read_from(jojobot_domain::log::Position::default(), 256)
        .await
        .expect("the durable log reads")
}

#[tokio::test]
async fn mail_import_baseline_without_legacy_tables_completes_once() {
    let pool = crate::testing::legacy_import_database("mail_import_baseline_empty")
        .await
        .unwrap();
    // The next baseline omits these tables. Keep the real migrated log schema.
    for query in [
        "DROP TABLE push_attempt",
        "DROP TABLE push_outbox",
        "DROP TABLE message_event",
        "DROP TABLE message_delivery",
        "DROP TABLE message",
        "DROP TABLE mailbox",
        "DROP TABLE store_pass",
    ] {
        sqlx::query(query).execute(&pool).await.unwrap();
    }
    let writer = crate::writer::Writer::default();
    assert!(!mail_import_done(&writer, &pool).await.unwrap());
    assert_eq!(
        import_mail_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .expect("a baseline without legacy mail tables completes the import"),
        ImportOutcome::Done { events: 1 }
    );
    assert!(mail_import_done(&writer, &pool).await.unwrap());
    let imported = baseline_batches(&writer, &pool).await;
    let events: Vec<_> = imported
        .iter()
        .flat_map(|batch| batch.members())
        .filter_map(|bytes| {
            crate::family_codec::decode_own::<MailEvent>(bytes)
                .unwrap()
                .map(|event| event.payload)
        })
        .collect();
    assert_eq!(events, [MailEvent::MailImportCompleted]);

    // A completed import must consult the marker before any old-table query.
    sqlx::query("CREATE TABLE message (id TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        import_mail_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
    assert_eq!(baseline_batches(&writer, &pool).await, imported);
}

#[tokio::test]
async fn mail_import_baseline_without_the_pass_table_completes() {
    let pool = crate::testing::legacy_import_database("mail_import_baseline_no_pass")
        .await
        .unwrap();
    sqlx::query("DROP TABLE store_pass")
        .execute(&pool)
        .await
        .unwrap();
    let writer = crate::writer::Writer::default();
    assert_eq!(
        import_mail_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .expect("a missing retired pass table is empty"),
        ImportOutcome::Done { events: 1 }
    );
    assert!(mail_import_done(&writer, &pool).await.unwrap());
}

#[tokio::test]
async fn mail_import_baseline_missing_history_keeps_the_message_rows() {
    let pool = crate::testing::legacy_import_database("mail_import_baseline_no_history")
        .await
        .unwrap();
    sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('alpha', 'bot:alpha')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO message (id, mailbox, ordinal, body, sender, sent_at, state) VALUES ('m1', 'alpha', 1, 'alpha', 'bot:beta', '2026-01-01T00:00:00Z', 'new')")
        .execute(&pool).await.unwrap();
    sqlx::query("DROP TABLE message_event")
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx)
        .await
        .expect("a missing history table does not hide present messages");
    tx.rollback().await.unwrap();
    assert_eq!(rows.boxes.len(), 1);
    assert_eq!(rows.messages.len(), 1);
    assert_eq!(cell(&rows.messages[0], "id"), Some("m1"));
    assert!(rows.history.is_empty());
}

#[tokio::test]
async fn mail_import_baseline_present_but_unreadable_table_stops_activation() {
    let pool = crate::testing::legacy_import_database("mail_import_baseline_unreadable")
        .await
        .unwrap();
    sqlx::query("ALTER TABLE message RENAME COLUMN body TO alpha_body")
        .execute(&pool)
        .await
        .unwrap();
    let writer = crate::writer::Writer::default();
    let before = baseline_batches(&writer, &pool).await;
    let outcome = import_mail_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH).await;
    assert!(
        matches!(outcome, Err(ImportError::Store(_))),
        "an existing unreadable table must fail: {outcome:?}"
    );
    assert!(!mail_import_done(&writer, &pool).await.unwrap());
    assert_eq!(baseline_batches(&writer, &pool).await, before);
}
