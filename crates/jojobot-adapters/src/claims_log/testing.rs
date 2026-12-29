//! What only the cases call.

use super::*;

/// Replay durable claims for the one-time migration guard and offline inspection.
/// A start restores the memory from its snapshot and the events after it.
///
/// **A member of any family that this build cannot read is an error**, as it is to a full
/// replay: the guard lets a migration drop a table only when this build can read the whole log.
pub async fn stored_state(pool: &sqlx::MySqlPool) -> Result<State, String> {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut memory = jojobot_domain::log::projection::Memory::default();
    for payload in payloads {
        let batch = crate::dolt_log::StoredBatch::decode(&payload).map_err(|e| e.to_string())?;
        crate::writer::read_into(&mut memory, &batch)?;
    }
    Ok(memory.claims)
}
