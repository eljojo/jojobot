use super::*;
use crate::dolt::sessions::DoltSessions;
use jiff::{Timestamp, civil::date};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::{CharterChange, MintedRun, NewEntry, NewSession, Sessions, Sid};
use jojobot_domain::usage::{CallKey, CallOutcome};

#[tokio::test]
async fn session_import_reader_keeps_the_rows_the_legacy_adapter_emits() {
    let pool = crate::testing::shared_database("session_import_reader")
        .await
        .unwrap();
    let at: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
    let sessions = DoltSessions::open(pool.clone()).on_clock(Clock::stating(date(2026, 1, 1)));
    let bot = EntityId("bot:alpha".into());
    let minted = MintedRun {
        name: Sid("beta".into()),
        key_hash: "a".repeat(64),
        bot: bot.clone(),
        zone: Some("UTC".into()),
        day: Some(date(2026, 1, 1)),
        minted_at: at,
    };
    sessions.note_minted(&minted).await.unwrap();
    let run = sessions
        .begin(NewSession {
            bot: bot.clone(),
            sid: Sid("k3f9".into()),
            focus: "working".into(),
            started_at: at,
            timezone: Some("UTC".into()),
            started_on: None,
            id: None,
            key_hash: Some("b".repeat(64)),
        })
        .await
        .unwrap();
    let entry = sessions
        .append(&run.id, NewEntry::manual("first", at, None))
        .await
        .unwrap();
    sessions.amend_last(&run.id, "second").await.unwrap();
    sessions.set_agent(&run.id, "gamma").await.unwrap();
    sessions
        .note_charter_change(
            &bot,
            CharterChange {
                by: EntityId("bot:beta".into()),
                at,
            },
            Some("k3f9"),
        )
        .await
        .unwrap();
    sessions
        .count_call(&CallKey {
            bot: Some(bot),
            run: Some("k3f9".into()),
            day: date(2026, 1, 1),
            verb: "recall".into(),
            outcome: CallOutcome::Landed,
        })
        .await
        .unwrap();
    sessions
        .add_served(&run.id, 17, date(2026, 1, 1))
        .await
        .unwrap();
    // This is the nullable shape that migrations before 0084 actually left.
    sqlx::query("INSERT INTO session_write (session, ordinal) VALUES (?, 50)")
        .bind(run.id.as_str())
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let rows = read_rows(&mut tx).await.unwrap();
    assert_eq!(rows.sessions.len(), 1);
    assert_eq!(rows.sessions[0]["id"].as_deref(), Some(run.id.as_str()));
    assert_eq!(rows.sessions[0]["agent"].as_deref(), Some("gamma"));
    assert_eq!(rows.sessions[0]["served_chars"].as_deref(), Some("17"));
    assert_eq!(rows.keys.len(), 1);
    assert_eq!(rows.keys[0]["name"].as_deref(), Some("beta"));
    assert_eq!(rows.entries.len(), 1);
    assert_eq!(rows.entries[0]["id"].as_deref(), Some(entry.id.as_str()));
    assert_eq!(rows.entries[0]["text"].as_deref(), Some("second"));
    assert_eq!(rows.wordings.len(), 2);
    assert_eq!(rows.wordings[0]["text"].as_deref(), Some("first"));
    assert_eq!(rows.wordings[1]["ordinal"].as_deref(), Some("2"));
    let old = rows.history.last().unwrap();
    assert_eq!(old["ordinal"].as_deref(), Some("50"));
    for field in ["written_at", "changed", "value"] {
        assert_eq!(old[field], None);
    }
    assert_eq!(rows.charters.len(), 1);
    assert_eq!(rows.charter_history.len(), 1);
    assert_eq!(
        rows.charter_history[0]["changed_by_session"].as_deref(),
        Some("k3f9")
    );
    assert_eq!(rows.calls.len(), 1);
    assert_eq!(rows.calls[0]["calls"].as_deref(), Some("1"));
    assert_eq!(rows.calls[0]["day"].as_deref(), Some("2026-01-01"));
    assert_eq!(rows.run_calls.len(), 1);
    assert_eq!(rows.run_calls[0]["calls"].as_deref(), Some("1"));
    assert!(!rows.run_calls[0].contains_key("day"));
    assert_eq!(rows.served.len(), 1);
    assert_eq!(rows.served[0]["chars"].as_deref(), Some("17"));
    assert_eq!(read_rows(&mut tx).await.unwrap(), rows);
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    for handle in ["bot:alpha", "bot:beta"] {
        world
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId(handle.into()),
                handle.to_string(),
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let known = world.reads.list_entities(None).await.unwrap();
    let events = map_rows(&rows, &known, &[]).unwrap();
    let state = jojobot_domain::log::sessions::State::replay(&events).unwrap();
    let imported = jojobot_domain::log::sessions::all_sessions(&state).unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(
        imported[0].entries,
        sessions.read_session(&run.id).await.unwrap().entries
    );
    assert_eq!(imported[0].served_chars, 17);
    assert_eq!(
        jojobot_domain::log::sessions::journal_history(&state, &imported[0].run, &entry.id)
            .unwrap(),
        sessions.journal_history(&run.id, &entry.id).await.unwrap()
    );
    assert_eq!(
        jojobot_domain::log::sessions::session_history(&state, &imported[0].run).unwrap(),
        sessions.session_history(&run.id).await.unwrap()
    );
    assert!(state.import_completed());
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(read_rows(&mut tx).await.unwrap(), rows);
    tx.rollback().await.unwrap();
    use jojobot_domain::log::sessions as family;
    let owner = jojobot_domain::log::ObjectId(
        known
            .iter()
            .find(|e| e.id.as_str() == "bot:alpha")
            .unwrap()
            .badge
            .clone()
            .unwrap(),
    );
    assert_eq!(imported[0].bot, owner);
    let verifier = family::Verifier::try_from("b".repeat(64)).unwrap();
    assert_eq!(
        family::resolve_verifier(&state, &verifier, at),
        Some(&imported[0].run)
    );
    let beta = jojobot_domain::log::ObjectId(
        known
            .iter()
            .find(|e| e.id.as_str() == "bot:beta")
            .unwrap()
            .badge
            .clone()
            .unwrap(),
    );
    assert_eq!(
        family::charter_change(&state, &owner),
        Some(family::CharterNotice {
            by: beta.clone(),
            at
        })
    );
    let charter = family::imported_charters(&state, &owner).collect::<Vec<_>>();
    assert_eq!(charter.len(), 1);
    assert_eq!(charter[0].history.len(), 1);
    assert_eq!(charter[0].history[0].ordinal, 1);
    assert_eq!(charter[0].history[0].by, beta);
    assert_eq!(
        charter[0].history[0].run.as_ref().map(|run| run.0.as_str()),
        Some("k3f9")
    );
    let minted = family::minted_without_a_card(&state, at);
    assert_eq!(minted.len(), 1);
    assert_eq!(minted[0].run.0, "beta");
    assert_eq!(minted[0].bot, owner);
    assert_eq!(minted[0].zone.as_deref(), Some("UTC"));
    assert_eq!(minted[0].day, Some(date(2026, 1, 1)));
    assert_eq!(minted[0].minted_at, at);
    assert_eq!(minted[0].verifier.as_str(), "a".repeat(64));
    assert_eq!(family::unreadable_observations(&state).len(), 1);
    let raw: RawRow = family::unreadable_observations(&state)[0]
        .raw
        .iter()
        .map(|cell| (cell.column.clone(), cell.value.clone()))
        .collect();
    assert_eq!(raw, rows.history.last().unwrap().clone());
    for event in &events {
        let envelope = jojobot_domain::log::Event {
            event_kind: String::new(),
            meaning_version: 0,
            actor: None,
            run: None,
            session_card: None,
            request: None,
            part: None,
            occurred_at: None,
            written_at: Some(at),
            imported_source_time: None,
            payload: event.clone(),
        };
        let bytes = crate::family_codec::encode(&envelope).unwrap();
        assert_eq!(
            crate::family_codec::decode_own::<family::SessionEvent>(&bytes)
                .unwrap()
                .unwrap()
                .payload,
            *event
        );
    }
    let mut mentions = rows.clone();
    mentions.sessions[0].insert("focus".into(), Some("@bot:alpha".into()));
    mentions.entries[0].insert("text".into(), Some("@bot:beta".into()));
    let mapped = family::State::replay(&map_rows(&mentions, &known, &[]).unwrap()).unwrap();
    let mapped = family::all_sessions(&mapped).unwrap().remove(0);
    let kinds = jojobot_domain::memory::kinds::KindSet::shipped();
    assert_eq!(
        mapped.focus,
        jojobot_domain::memory::mention::resolved(&kinds, "@bot:alpha", &known).unwrap()
    );
    assert_eq!(
        mapped.entries[0].text,
        jojobot_domain::memory::mention::resolved(&kinds, "@bot:beta", &known).unwrap()
    );
    let mut no_key = rows.clone();
    no_key.sessions[0].insert("key_hash".into(), None);
    assert!(map_rows(&no_key, &known, &[]).is_err());
    let mut duplicate = rows.clone();
    duplicate.keys[0].insert("key_hash".into(), Some("b".repeat(64)));
    assert!(map_rows(&duplicate, &known, &[]).is_err());
    let mut live = state.clone();
    let focus = family::prepare_focus(&live, &imported[0].run, "next", at).unwrap();
    for event in &focus.events {
        live.apply(event).unwrap();
    }
    assert_eq!(
        family::session_history(&live, &imported[0].run)
            .unwrap()
            .last()
            .unwrap()
            .ordinal,
        51
    );
    let former = [jojobot_domain::memory::FormerHandle {
        former: EntityId("bot:gamma".into()),
        badge: owner.0.clone(),
        changed_at: date(2026, 1, 1),
    }];
    for name in ["bot:alpha", "bot:gamma", owner.0.as_str()] {
        let mut renamed = rows.clone();
        renamed.sessions[0].insert("bot".into(), Some(name.into()));
        let renamed = family::State::replay(&map_rows(&renamed, &known, &former).unwrap()).unwrap();
        assert_eq!(family::all_sessions(&renamed).unwrap()[0].bot, owner);
    }
    sessions.reset_served(&run.id).await.unwrap();
    sessions
        .add_served(&run.id, 3, date(2026, 1, 2))
        .await
        .unwrap();
    sessions
        .count_call(&CallKey {
            bot: Some(EntityId("bot:alpha".into())),
            run: Some("k3f9".into()),
            day: date(2026, 1, 2),
            verb: "recall".into(),
            outcome: CallOutcome::Landed,
        })
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let compacted = read_rows(&mut tx).await.unwrap();
    let mut state = family::State::replay(&map_rows(&compacted, &known, &[]).unwrap()).unwrap();
    let held = family::all_sessions(&state).unwrap().remove(0);
    assert_eq!(held.served_chars, 3);
    assert_eq!(
        family::served_days(&state)
            .iter()
            .map(|day| day.chars)
            .sum::<u64>(),
        20
    );
    assert_eq!(
        family::call_counts(&state)
            .unwrap()
            .iter()
            .map(|count| count.count)
            .sum::<u64>(),
        2
    );
    assert_eq!(family::run_calls(&state, &held.run).unwrap()[0].count, 2);
    let plan = family::prepare_served(&state, &held.run, date(2026, 1, 2), 5).unwrap();
    for event in &plan.events {
        state.apply(event).unwrap();
    }
    assert_eq!(family::session(&state, &held.run).unwrap().served_chars, 8);
    assert_eq!(
        family::served_days(&state)
            .iter()
            .map(|day| day.chars)
            .sum::<u64>(),
        25
    );
    let plan = family::prepare_reset_served(&state, &held.run, &[], at).unwrap();
    assert_eq!(plan.answer, 8);
    for event in &plan.events {
        state.apply(event).unwrap();
    }
    assert_eq!(family::session(&state, &held.run).unwrap().served_chars, 0);
    let no_wordings = Rows {
        wordings: Vec::new(),
        ..rows
    };
    let mut state = family::State::replay(&map_rows(&no_wordings, &known, &[]).unwrap()).unwrap();
    assert!(
        family::journal_history(&state, &held.run, &entry.id)
            .unwrap()
            .is_empty()
    );
    let plan = family::prepare_amend_last(&state, &held.run, "third", at).unwrap();
    for event in &plan.events {
        state.apply(event).unwrap();
    }
    assert_eq!(
        family::journal_history(&state, &held.run, &entry.id).unwrap()[0].revision,
        1
    );
}

#[tokio::test]
async fn session_import_reader_treats_absent_tables_as_empty_and_reports_existing_table_errors() {
    let pool = crate::testing::shared_database("session_import_empty")
        .await
        .unwrap();
    remove_tables(&pool).await;
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(read_rows(&mut tx).await.unwrap(), Rows::default());
    tx.rollback().await.unwrap();
    sqlx::query("CREATE TABLE session (id VARCHAR(64) PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        read_rows(&mut tx).await,
        Err(ImportError::Store(_))
    ));
}

pub(super) async fn remove_tables(pool: &sqlx::MySqlPool) {
    for table in [
        "session",
        "session_key",
        "session_write",
        "journal_entry",
        "journal_entry_write",
        "charter_change",
        "charter_change_write",
        "tool_call_count",
        "run_call_count",
        "served_day",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE {table}")))
            .execute(pool)
            .await
            .unwrap();
    }
}
