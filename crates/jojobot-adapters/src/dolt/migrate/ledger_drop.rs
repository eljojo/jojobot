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
    "0128_request_receipt_leaves",
    "0129_request_part_leaves",
    "0130_app_write_leaves",
];

/// Each table with the SQL text of its primary key as a JSON array, and of one whole row
/// as a JSON object, so a row left out is logged and kept with every column it holds.
const TABLES: [(&str, &str, &str); 3] = [
    (
        "request_receipt",
        "JSON_ARRAY(bot_key, request_id)",
        "JSON_OBJECT('bot_key', bot_key, 'request_id', request_id, 'verb', verb, \
         'args_digest', args_digest, 'landed', landed, 'receipt', receipt, 'written_at', written_at)",
    ),
    (
        "request_part",
        "JSON_ARRAY(bot_key, request_id, part)",
        "JSON_OBJECT('bot_key', bot_key, 'request_id', request_id, 'part', part, 'verb', verb, \
         'args_digest', args_digest, 'landed', landed, 'note', note, 'written_at', written_at)",
    ),
    (
        "app_write",
        "JSON_ARRAY(app_id, event_key)",
        "JSON_OBJECT('app_id', app_id, 'event_key', event_key, 'digest', digest, \
         'landed', landed, 'written_at', written_at)",
    ),
];

/// **Refuse the drop of a ledger table unless the log holds every row of every table
/// that still stands.** A table holds enough when the log has an imported event
/// for each row the 9.3.3 import could read, matched by the row's primary key, so an event
/// of another row does not stand in for a row. That import
/// left out a row whose `written_at` does not parse, and no release can import it now,
/// so such a row is not counted. Nothing is dropped when a table is short, and the
/// refusal names each short table's counts and the way out.
///
/// **A row left out is copied and logged once, by the migration that drops its table**, with
/// its table, its key and its whole row. Each table is copied just before it drops, so a
/// copy that fails leaves that table and the ones after it standing.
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
    // **The identity of each imported row, by its table's primary key**, so a table is
    // held by the rows it has and not by how many events share its kind.
    let mut imported: [std::collections::HashSet<Vec<String>>; 3] = Default::default();
    for event in &events {
        if let LedgerEvent::Imported { row, .. } = event {
            match row {
                LegacyRow::RequestReceipt {
                    bot_key,
                    request_id,
                    ..
                } => imported[0].insert(vec![bot_key.0.clone(), request_id.0.clone()]),
                LegacyRow::RequestPart {
                    bot_key,
                    request_id,
                    part,
                    ..
                } => {
                    imported[1].insert(vec![bot_key.0.clone(), request_id.0.clone(), part.clone()])
                }
                LegacyRow::AppWrite {
                    app_id, event_key, ..
                } => imported[2].insert(vec![app_id.clone(), event_key.clone()]),
            };
        }
    }
    let mut short = Vec::new();
    let mut unreadable = Vec::new();
    for (kind, (table, key, row)) in TABLES.iter().enumerate() {
        if !object_exists(pool, table).await? {
            continue;
        }
        let stamps: Vec<(String, String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT CAST({key} AS CHAR), CAST({row} AS CHAR), written_at FROM {table}"
        )))
        .fetch_all(pool)
        .await
        .map_err(|e| failure(version, e))?;
        let (mut rows, mut held) = (0, 0);
        for (key, row, written_at) in stamps {
            if written_at.parse::<jiff::Timestamp>().is_ok() {
                rows += 1;
                let identity: Option<Vec<String>> = serde_json::from_str(&key).ok();
                if identity.is_some_and(|identity| imported[kind].contains(&identity)) {
                    held += 1;
                }
            } else if version == DROPS[kind] {
                unreadable.push((*table, key, row));
            }
        }
        if held < rows {
            short.push(format!("{table}: {rows} rows, {held} events"));
        }
    }
    if short.is_empty() {
        keep_the_rows(pool, version, &unreadable).await?;
        for (table, key, row) in unreadable {
            tracing::warn!(
                table,
                key,
                row,
                "an old ledger row has an unreadable time and was never imported; \
                 it is dropped with its table and kept in ledger_rows_unparsed"
            );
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

/// **Copy each row the log lacks into `ledger_rows_unparsed` before its table drops.** The
/// insert ignores a key already there, so a drop that runs again after a failure leaves one
/// copy. `IGNORE` also turns other insert errors into warnings, so each row is read back
/// whole, and a copy that does not hold it refuses the drop: an erased row with no copy is
/// the loss this guard exists to prevent. No commit is made: a migration writes no history.
async fn keep_the_rows(
    pool: &MySqlPool,
    version: &str,
    unreadable: &[(&str, String, String)],
) -> Result<(), MigrateError> {
    let kept = |e: sqlx::Error| {
        tracing::error!(version, error = %e, "the rows could not be kept before a drop");
        MigrateError::Failed {
            version: version.to_string(),
            why: "the unreadable rows could not be copied, so nothing was dropped".into(),
        }
    };
    for (table, key, row) in unreadable {
        sqlx::query(
            "INSERT IGNORE INTO ledger_rows_unparsed (source_table, key_digest, source_key, row_json) \
             VALUES (?, SHA2(?, 256), ?, ?)",
        )
        .bind(*table)
        .bind(key)
        .bind(key)
        .bind(row)
        .execute(pool)
        .await
        .map_err(kept)?;
        let held: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM ledger_rows_unparsed \
             WHERE source_table = ? AND key_digest = SHA2(?, 256) AND row_json = ?",
        )
        .bind(*table)
        .bind(key)
        .bind(row)
        .fetch_one(pool)
        .await
        .map_err(kept)?;
        if held == 0 {
            tracing::error!(
                version,
                table,
                key,
                "the copy does not hold a row the drop would erase"
            );
            return Err(MigrateError::Failed {
                version: version.to_string(),
                why: format!(
                    "ledger_rows_unparsed does not hold a row of {table} that the log lacks, so nothing was dropped"
                ),
            });
        }
    }
    Ok(())
}
