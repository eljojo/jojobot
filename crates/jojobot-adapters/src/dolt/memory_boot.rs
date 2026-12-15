//! Historical schema rows read once at boot, before the log declares them.

use jojobot_domain::memory::{MemoryError, types::Origin};
use sqlx::{MySqlPool, Row};

/// **The keys the type table says a caller declared**, each as `(type_name, owner, key)`.
/// `owner` is `kind` for the keys of a kind and `type` for a declared schema. The boot reads
/// them once, to refuse a store in which a caller took over a key under a name the build
/// ships: the log holds no owner per key, so nothing else could carry that takeover.
pub async fn declared_key_rows(
    pool: &MySqlPool,
) -> Result<Vec<(String, String, String)>, MemoryError> {
    let rows = sqlx::query(
        "SELECT type_name, owner, key_name FROM type_field WHERE origin = ?
         ORDER BY type_name, owner, ordinal",
    )
    .bind(Origin::Declared.as_token())
    .fetch_all(pool)
    .await
    .map_err(store)?;
    Ok(rows
        .iter()
        .map(|row| (row.get("type_name"), row.get("owner"), row.get("key_name")))
        .collect())
}

pub(crate) fn store(e: sqlx::Error) -> MemoryError {
    if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("40001") {
        tracing::warn!(error = %e, "a write conflicted with another landing the same instant");
        return MemoryError::Conflict;
    }
    if let Some(rule) = super::refused_rule(&e) {
        tracing::error!(error = %e, rule, "the memory store refused a write on a rule it enforces");
        return MemoryError::Refused(rule.to_string());
    }
    tracing::error!(error = %e, "the memory store failed");
    crate::writer::sql::store_error(e)
}
