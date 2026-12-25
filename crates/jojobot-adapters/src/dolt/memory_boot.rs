//! The one mapping of a store failure into a memory error.

use jojobot_domain::memory::MemoryError;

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
