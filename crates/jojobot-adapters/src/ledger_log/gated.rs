//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use jojobot_domain::log::projection::Member;

use super::*;

/// **Every ledger event the log holds, oldest first**, read from the stored batches
/// with no log opened over them. A member of another family is skipped.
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
        let batch =
            crate::dolt_log::DoltLog::decode_stored(&payload).map_err(|e| store(e.to_string()))?;
        for bytes in batch.members() {
            if let Member::Ledger(event) =
                crate::codec::decode(bytes).map_err(|e| store(e.to_string()))?
            {
                events.push(event);
            }
        }
    }
    Ok(events)
}
