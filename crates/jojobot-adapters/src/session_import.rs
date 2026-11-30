//! Read the legacy session tables inside the import writer transaction.
//! Missing tables are empty; a failed read of a table that exists is an error.

use sqlx::{Column, MySql, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};

mod activation;
pub use activation::{
    ImportOutcome, import_sessions_once, require_sessions_import, sessions_import_done,
};

pub type RawRow = BTreeMap<String, Option<String>>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    pub sessions: Vec<RawRow>,
    pub keys: Vec<RawRow>,
    pub history: Vec<RawRow>,
    pub entries: Vec<RawRow>,
    pub wordings: Vec<RawRow>,
    pub charters: Vec<RawRow>,
    pub charter_history: Vec<RawRow>,
    pub calls: Vec<RawRow>,
    pub run_calls: Vec<RawRow>,
    pub served: Vec<RawRow>,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("session import could not reach the store: {0}")]
    Store(String),
    #[error("session import cannot map a stored row: {0}")]
    Row(String),
    #[error("session writes wait until SessionsImportCompleted")]
    Inactive,
    #[error("session import commit outcome is unknown")]
    Indeterminate,
}

fn failed(error: impl std::fmt::Display) -> ImportError {
    ImportError::Store(error.to_string())
}

/// Numeric cells are decimal text, and NULL cells remain present as NULL.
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
    Ok(Rows {
        sessions: read(tx, &tables, "session", "SELECT id, sid, key_hash, agent, bot, focus, started_at, state, timezone, started_on, CAST(served_chars AS CHAR) AS served_chars, stated_day, wrap_window, charter_told_at, retired_key_hash, retired_at, retired_by, taken_at, displaced_by FROM session ORDER BY id").await?,
        keys: read(tx, &tables, "session_key", "SELECT name, key_hash, bot, zone, day, minted_at FROM session_key ORDER BY name").await?,
        history: read(tx, &tables, "session_write", "SELECT session, CAST(ordinal AS CHAR) AS ordinal, written_at, changed, value FROM session_write ORDER BY session, ordinal").await?,
        entries: read(tx, &tables, "journal_entry", "SELECT session, id, CAST(ordinal AS CHAR) AS ordinal, at, text, touched, beat, happened_on, CAST(closing AS CHAR) AS closing, closing_focus FROM journal_entry ORDER BY session, ordinal").await?,
        wordings: read(tx, &tables, "journal_entry_write", "SELECT session, entry, CAST(ordinal AS CHAR) AS ordinal, text, touched, written_at FROM journal_entry_write ORDER BY session, entry, ordinal").await?,
        charters: read(tx, &tables, "charter_change", "SELECT bot, changed_by, changed_at FROM charter_change ORDER BY bot").await?,
        charter_history: read(tx, &tables, "charter_change_write", "SELECT bot, CAST(ordinal AS CHAR) AS ordinal, changed_by, changed_by_session, changed_at FROM charter_change_write ORDER BY bot, ordinal").await?,
        calls: read(tx, &tables, "tool_call_count", "SELECT bot_key, day, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls FROM tool_call_count ORDER BY bot_key, day, verb, outcome, fix_by, code").await?,
        run_calls: read(tx, &tables, "run_call_count", "SELECT run, verb, outcome, fix_by, code, CAST(calls AS CHAR) AS calls FROM run_call_count ORDER BY run, verb, outcome, fix_by, code").await?,
        served: read(tx, &tables, "served_day", "SELECT session, day, CAST(chars AS CHAR) AS chars FROM served_day ORDER BY session, day").await?,
    })
}

#[cfg(test)]
mod tests;

mod mapper;
pub use mapper::map_rows;

#[cfg(test)]
mod review_tests;
