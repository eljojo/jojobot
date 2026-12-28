//! **The claims family's events, as the log stores them.** Claim, field and identity events are
//! the log envelope with a typed payload ([`codec`]). The ledger seam holds the claims
//! [`State`], replays these events into it and stages new ones; this module holds only what the
//! seam calls: the codec, [`apply`] (which warns when a durable log repairs a duplicate handle)
//! and [`report_replay`]. A read is answered from the seam's State and touches no store
//! (decision log 292).

use jojobot_domain::log::Position;
use jojobot_domain::log::claims::{ClaimEvent, State};
use jojobot_domain::log::projection::{ApplyError, Member, State as Projection};

#[cfg(any(test, feature = "testing"))]
use crate::replica::{Replica, StoredBatch};

pub mod codec;

#[cfg(test)]
mod codec_tests;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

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

#[cfg(test)]
pub(crate) mod test_only;
