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

/// The table, and the events of the log that stand for its rows.
const TABLES: [&str; 3] = ["request_receipt", "request_part", "app_write"];

/// **Refuse the drop of a ledger table unless the log holds every row of every table
/// that still stands.** A table holds enough when the log has at least as many imported
/// events of its kind as the table has rows. Nothing is dropped, and the refusal names
/// each short table's counts and the way out.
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
    for (kind, table) in TABLES.iter().enumerate() {
        if !object_exists(pool, table).await? {
            continue;
        }
        let rows: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                .fetch_one(pool)
                .await
                .map_err(|e| failure(version, e))?;
        let held = imported(kind);
        if (held as i64) < rows {
            short.push(format!("{table}: {rows} rows, {held} events"));
        }
    }
    if short.is_empty() {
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
