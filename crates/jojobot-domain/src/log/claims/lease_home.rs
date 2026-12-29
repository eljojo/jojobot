//! **HEARTBEAT (rule 743): the home a role's renewals are kept in.** A renewal is a
//! heartbeat: the holder is alive and only the moment changes, so no event records it.
//! The memory holds the moment (see [`note_lease`](super::State::note_lease)) and answers
//! every read and every claim from it; one row for each role keeps it for the next start.
//! This is permanent by the operator's ruling, so nothing here carries a release date.
//!
//! **A row is never taken back.** A claim, a release and a merge write `claimed_at` as an
//! event, and a renewal older than the write that holds the moment is not served, whether the
//! memory or a row held it.

use async_trait::async_trait;
use jiff::Timestamp;

use crate::memory::EntityId;

/// **The heartbeat home**, as the writer asks of it. The store implements it; a case implements
/// it over a map.
#[async_trait]
pub trait LeaseHome: Send + Sync {
    /// Keep `moment` as the renewal of the role filed under `role`, replacing its row. The
    /// memory holds the renewal already, so a home that cannot keep it says so in the log.
    async fn keep(&self, role: &EntityId, moment: Timestamp, kept_at: Timestamp);
}

/// **The key the rows file a State object under.** A stored thing is filed under its
/// own id. A record the build supplies has no row, so the rows file it by the handle
/// it answers to; the State names it by its permanent supply identity, which no row
/// reader looks for.
pub fn storage_key_in(state: &super::State, object: &crate::log::ObjectId) -> EntityId {
    match object.0.strip_prefix(super::import::SUPPLY_PREFIX) {
        Some(first_handle) => state
            .handle(object)
            .unwrap_or_else(|| EntityId(first_handle.to_string())),
        None => EntityId(object.0.clone()),
    }
}
