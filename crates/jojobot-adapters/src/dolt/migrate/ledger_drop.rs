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

/// Each table with the SQL text of a row's key. The 9.3.3 import named a row by these
/// parts when it left the row out.
const TABLES: [(&str, &str); 3] = [
    ("request_receipt", "CONCAT_WS('/', bot_key, request_id)"),
    ("request_part", "CONCAT_WS('/', bot_key, request_id, part)"),
    ("app_write", "CONCAT_WS('/', app_id, event_key)"),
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
            "SELECT {key}, written_at FROM {table}"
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
        for (table, row, written_at) in unreadable {
            tracing::warn!(
                table,
                row,
                written_at,
                "an old ledger row has an unreadable time and was never imported; it is dropped with its table"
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
