//! **The one small port a write reaches the log through.** A write body in
//! [`Writes`](super::Writes) decides over the claims State and commits what it
//! decided; it needs three things of the log and no more: to read the State
//! ([`ClaimsLender`]), to bring the State level with the log, and to append one
//! batch. The ledger seam implements it, and so a body runs the same over the real
//! log and over an in-memory one (rule 806).

use async_trait::async_trait;
use jiff::Timestamp;

use super::{ClaimEvent, ClaimsLender};
use crate::log::Event;
use crate::memory::MemoryError;
use crate::request::events::LedgerEvent;

/// **What a write body asks of the log.**
#[async_trait]
pub trait WritePort: ClaimsLender {
    /// Bring the State level with the log when an earlier commit's outcome was not
    /// known, so the write is decided over what the log holds.
    async fn settle(&self) -> Result<(), MemoryError>;

    /// **Commit one write as one append.** The ledger events and the claims events
    /// are one batch: the log holds all of it or none. A commit whose outcome is not
    /// known answers [`MemoryError::Indeterminate`] and leaves the next write to
    /// settle first; a log that another writer moved answers
    /// [`MemoryError::Conflict`], and the caller decides the write again.
    async fn submit(
        &self,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), MemoryError>;
}
