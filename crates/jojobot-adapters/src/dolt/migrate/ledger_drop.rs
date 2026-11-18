//! **The check before the three retired ledger tables are dropped.** A drop erases rows,
//! and a store whose import never ran, or whose events a restore removed, holds rows the
//! log does not. The log is read in code, because the events are encoded batches that no
//! single statement can count.

use jojobot_domain::request::events::{LedgerEvent, LegacyRow};
use sqlx::MySqlPool;

use super::{MigrateError, failure, object_exists};
use crate::ledger_log;

/// The versions that drop a ledger table. The first one reached checks all three, so a
/// refusal drops nothing, and a table dropped by an earlier start is not asked again.
const DROPS: [&str; 3] = [
    "0127_request_receipt_leaves",
    "0128_request_part_leaves",
    "0129_app_write_leaves",
];

/// Each table with the SQL text of one whole row, as JSON text, so a row left out is
/// logged and kept with every column it holds.
const TABLES: [(&str, &str); 3] = [
    (
        "request_receipt",
        "JSON_OBJECT('bot_key', bot_key, 'request_id', request_id, 'verb', verb, \
         'args_digest', args_digest, 'landed', landed, 'receipt', receipt, 'written_at', written_at)",
    ),
    (
        "request_part",
        "JSON_OBJECT('bot_key', bot_key, 'request_id', request_id, 'part', part, 'verb', verb, \
         'args_digest', args_digest, 'landed', landed, 'note', note, 'written_at', written_at)",
    ),
    (
        "app_write",
        "JSON_OBJECT('app_id', app_id, 'event_key', event_key, 'digest', digest, \
         'landed', landed, 'written_at', written_at)",
    ),
];

/// **Refuse the drop of a ledger table unless the log holds every row of every table
/// that still stands.** A table holds enough when the log has at least as many imported
/// events of its kind as the table has rows the 9.3.3 import could read. That import
/// left out a row whose `written_at` does not parse, and no release can import it now,
/// so such a row is not counted. Nothing is dropped when a table is short, and the
/// refusal names each short table's counts and the way out.
///
/// **A row left out is logged, once, by the migration that drops its table**, with its
/// table, its key and its raw `written_at`, so the drop erases nothing unseen.
pub(super) async fn refuse_unless_the_log_holds_the_rows(
    pool: &MySqlPool,
    version: &str,
) -> Result<(), MigrateError> {
    if !DROPS.contains(&version) {
        return Ok(());
    }
    let events = ledger_log::read_events(pool).await.map_err(|e| {
        tracing::error!(version, error = %e, "the log could not be read before a drop");
        MigrateError::Failed {
            version: version.to_string(),
            why: "the log could not be read, so nothing was dropped".into(),
        }
    })?;
    let imported = |kind: usize| {
        events
            .iter()
            .filter(|event| match event {
                LedgerEvent::Imported { row, .. } => matches!(
                    (kind, row),
                    (0, LegacyRow::RequestReceipt { .. })
                        | (1, LegacyRow::RequestPart { .. })
                        | (2, LegacyRow::AppWrite { .. })
                ),
                _ => false,
            })
            .count()
    };
    let mut short = Vec::new();
    let mut unreadable = Vec::new();
    for (kind, (table, key)) in TABLES.iter().enumerate() {
        if !object_exists(pool, table).await? {
            continue;
        }
        let stamps: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT CAST({key} AS CHAR), written_at FROM {table}"
        )))
        .fetch_all(pool)
        .await
        .map_err(|e| failure(version, e))?;
        let mut rows = 0;
        for (row, written_at) in stamps {
            if written_at.parse::<jiff::Timestamp>().is_ok() {
                rows += 1;
            } else if version == DROPS[kind] {
                unreadable.push((*table, row, written_at));
            }
        }
        let held = imported(kind);
        if held < rows {
            short.push(format!("{table}: {rows} rows, {held} events"));
        }
    }
    if short.is_empty() {
        if !unreadable.is_empty() {
            let commit = keep_the_rows(pool, version, &unreadable).await?;
            for (table, row, _) in unreadable {
                tracing::warn!(
                    table,
                    row,
                    commit = %commit,
                    "an old ledger row has an unreadable time and was never imported; \
                     it is dropped with its table and stays readable in this commit"
                );
            }
        }
        return Ok(());
    }
    Err(MigrateError::Failed {
        version: version.to_string(),
        why: format!(
            "the old ledger tables hold rows the log does not, so nothing was dropped ({}). \
             Start the release that imports these tables into the log over this store, \
             then start this build",
            short.join("; ")
        ),
    })
}

/// **Commit the store before a drop that erases a row nobody imported**, and return the
/// commit that holds it. The row stays readable there, `AS OF` the commit, after its table
/// is gone. A store that cannot make the commit refuses the drop: an erased row with no
/// copy is the loss this guard exists to prevent. Nothing staged means the head already
/// holds every row, so the head is the commit.
async fn keep_the_rows(
    pool: &MySqlPool,
    version: &str,
    unreadable: &[(&str, String, String)],
) -> Result<String, MigrateError> {
    let kept = |e: sqlx::Error| {
        tracing::error!(version, error = %e, "the rows could not be kept before a drop");
        MigrateError::Failed {
            version: version.to_string(),
            why: "the unreadable rows could not be committed, so nothing was dropped".into(),
        }
    };
    sqlx::query("CALL DOLT_ADD('-A')")
        .execute(pool)
        .await
        .map_err(kept)?;
    let staged: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dolt_status WHERE staged")
        .fetch_one(pool)
        .await
        .map_err(kept)?;
    if staged > 0 {
        sqlx::query("CALL DOLT_COMMIT('-m', ?)")
            .bind(format!("before {version}: keep the unreadable ledger rows"))
            .execute(pool)
            .await
            .map_err(kept)?;
    }
    let commit: String = sqlx::query_scalar("SELECT commit_hash FROM dolt_log LIMIT 1")
        .fetch_one(pool)
        .await
        .map_err(kept)?;
    // **Staging skips a table that `dolt_ignore` names**, so the commit may not hold a
    // row at all. Each row is read back from it, whole, before the drop is allowed.
    for (table, row, _) in unreadable {
        let (_, expression) = TABLES
            .iter()
            .find(|(name, _)| name == table)
            .expect("a row comes from a listed table");
        let held: Result<i64, sqlx::Error> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} AS OF '{commit}' WHERE CAST({expression} AS CHAR) = ?"
        )))
        .bind(row)
        .fetch_one(pool)
        .await;
        if !matches!(held, Ok(n) if n > 0) {
            tracing::error!(version, table, row, commit = %commit, "the commit does not hold a row the drop would erase");
            return Err(MigrateError::Failed {
                version: version.to_string(),
                why: format!(
                    "the commit made before the drop does not hold a row of {table} that the log lacks, so nothing was dropped"
                ),
            });
        }
    }
    Ok(commit)
}
