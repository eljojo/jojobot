//! **What the request and app ledgers share with the event log.** The ledgers
//! live in a state held in memory by [`crate::ledger_seam::Seam`], which replays
//! this family's events from the log and stages new ones. This module holds the
//! family's error type, its representation version, the bound on a read, and the
//! codec that spells its events in the log.

use jojobot_domain::log::LogError;

pub mod codec;

#[cfg(test)]
mod tests;

pub(crate) const REPRESENTATION_VERSION: u32 = 1;
pub(crate) const READ_BOUND: usize = 256;

/// Why the ledger could not take or serve a batch.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LedgerError {
    /// The log or a stored event could not be read or written.
    #[error("the ledger could not reach the log: {0}")]
    Store(String),
    /// The batch is not valid against what the ledger holds. Nothing was appended.
    #[error("the ledger refused the batch: {0}")]
    Refused(String),
    /// Whether the batch committed is not known yet. The next write reads the
    /// tail and settles it.
    #[error("the ledger does not know whether the batch committed")]
    Indeterminate,
    /// Another writer took the position.
    #[error("another writer took the log position")]
    Conflict,
}

impl crate::writer::recovery::StoreError for LedgerError {
    fn store(why: String) -> Self {
        Self::Store(why)
    }
    fn indeterminate() -> Self {
        Self::Indeterminate
    }
    fn unknown(&self) -> bool {
        matches!(self, Self::Store(_) | Self::Indeterminate)
    }
}

pub(crate) fn refused(error: LogError) -> LedgerError {
    match error {
        LogError::Indeterminate => LedgerError::Indeterminate,
        LogError::Conflict => LedgerError::Conflict,
        other => LedgerError::Store(other.to_string()),
    }
}

pub(crate) fn unreadable(error: codec::DecodeError) -> LedgerError {
    LedgerError::Store(error.to_string())
}

/// **Every ledger event the log holds, oldest first**, read from the stored batches
/// with no log opened over them. A batch is a tuple whose last element is its members,
/// each a byte array; a member of another family is skipped.
pub(crate) async fn read_events(
    pool: &sqlx::MySqlPool,
) -> Result<Vec<jojobot_domain::request::events::LedgerEvent>, LedgerError> {
    let store = |why: String| LedgerError::Store(why);
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| store(e.to_string()))?;
    let mut events = Vec::new();
    for payload in payloads {
        let batch: serde_json::Value =
            serde_json::from_slice(&payload).map_err(|e| store(e.to_string()))?;
        let members = batch[5]
            .as_array()
            .ok_or_else(|| store("a stored batch holds no members".into()))?;
        for member in members {
            let bytes: Vec<u8> = member
                .as_array()
                .ok_or_else(|| store("a member is not bytes".into()))?
                .iter()
                .map(|byte| byte.as_u64().map(|b| b as u8))
                .collect::<Option<_>>()
                .ok_or_else(|| store("a member byte is out of range".into()))?;
            if let Some(event) = codec::decode_own(&bytes).map_err(|e| store(e.to_string()))? {
                events.push(event);
            }
        }
    }
    Ok(events)
}
