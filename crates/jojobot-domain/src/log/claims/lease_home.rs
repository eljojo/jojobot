//! **HEARTBEAT (rule 743): the home a role's renewals are kept in.** A renewal is a
//! heartbeat: the holder is alive and only the moment changes, so no event records it.
//! One row for each role keeps the moment for the next start. Once the row is written, the
//! memory holds it too (see [`note_lease`](super::State::note_lease)) and answers every read
//! and every claim from it.
//! This is permanent by the operator's ruling, so nothing here carries a release date.
//!
//! **A row is never taken back.** A claim, a release and a merge write `claimed_at` as an
//! event, and a renewal older than the write that holds the moment is not served, whether the
//! memory or a row held it.

use std::time::Instant;

use async_trait::async_trait;
use jiff::Timestamp;

use crate::memory::{EntityId, MemoryError};

/// **The heartbeat home**, as the writer asks of it. The store implements it; a case implements
/// it over a map.
#[async_trait]
pub trait LeaseHome: Send + Sync {
    /// **When a renewal that starts now has to have ended**: one deadline for every role and
    /// every statement of it, so a quiet store holds the writer no longer than one write does.
    fn deadline(&self) -> Instant;

    /// Keep `moment` as the renewal of the role filed under `role`, replacing its row. An error
    /// says that nobody knows the row holds it, and then the renewal is not served.
    async fn keep(
        &self,
        role: &EntityId,
        moment: Timestamp,
        kept_at: Timestamp,
        by: Instant,
    ) -> Result<(), MemoryError>;

    /// The moment the row of `role` holds, or none when it has no row. It is how a write whose
    /// answer was lost is told apart from one that did not land.
    async fn renewal(&self, role: &EntityId, by: Instant)
    -> Result<Option<Timestamp>, MemoryError>;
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
