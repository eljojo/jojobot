//! **The claims family's events, as the log stores them.** Claim, field and identity events are
//! the log envelope with a typed payload ([`codec`]). The ledger seam holds the claims
//! [`State`], replays these events into it and stages new ones; this module holds only what the
//! seam calls: the codec, [`apply`] (which warns when a durable log repairs a duplicate handle)
//! and [`report_replay`]. A read is answered from the seam's State and touches no store
//! (decision log 292).

use jojobot_domain::log::Position;
use jojobot_domain::log::claims::{ClaimEvent, State};
use jojobot_domain::log::projection::{ApplyError, Member, State as Projection};

use crate::replica::{Replica, StoredBatch};

pub mod codec;

#[cfg(test)]
mod codec_tests;

/// **Apply a member that sits at `position` in the log**: the one apply of the boot, the
/// catch-up and a committed write. The State says when a claim repaired a handle two records
/// held, and the warning is made here, because the State does no I/O.
pub(crate) fn apply(
    state: &mut Projection,
    member: &Member,
    position: Position,
) -> Result<(), ApplyError> {
    let applied = state.apply(member, position)?;
    if let Some(former) = applied.replaced_handle
        && let Member::Claims(event) = member
        && let ClaimEvent::AddressBound { object, address } = &event.payload
    {
        tracing::warn!(
            object = %object.0,
            former,
            current = %address,
            duplicate_handle_bindings = state.claims.duplicate_handle_bindings(),
            replacing_event_at = ?state.claims.last_duplicate_handle_binding_at(),
            "a durable claims binding replaced a live handle"
        );
    }
    Ok(())
}

pub(crate) fn report_replay(state: &State) {
    tracing::info!(
        duplicate_handle_bindings = state.duplicate_handle_bindings(),
        last_duplicate_handle_binding_at = ?state.last_duplicate_handle_binding_at(),
        "claims replay complete"
    );
}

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

#[cfg(test)]
pub(crate) mod test_only;
