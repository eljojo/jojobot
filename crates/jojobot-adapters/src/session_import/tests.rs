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
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(read_rows(&mut tx).await.unwrap(), rows);
}

#[tokio::test]
async fn session_import_reader_treats_absent_tables_as_empty_and_reports_existing_table_errors() {
    let pool = crate::testing::shared_database("session_import_empty")
        .await
        .unwrap();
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
            .execute(&pool)
            .await
            .unwrap();
    }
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
