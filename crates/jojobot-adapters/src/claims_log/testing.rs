//! What only the cases call.

use super::*;
use crate::replica::{Replica, StoredBatch};

/// Replay durable claims for the one-time migration guard and offline inspection.
/// Runtime startup restores the seam from its snapshot and tail.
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
    let mut replica = Replica::empty();
    for payload in payloads {
        let batch = crate::dolt_log::DoltLog::decode_stored(&payload).map_err(|e| e.to_string())?;
        let batch = StoredBatch::read(&batch).map_err(|e| e.to_string())?;
        replica.apply_claims(&batch)?;
    }
    Ok(std::sync::Arc::unwrap_or_clone(replica.projection).claims)
}
