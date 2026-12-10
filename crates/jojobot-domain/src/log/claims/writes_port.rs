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
use crate::request::Reservation;
use crate::request::events::LedgerEvent;

/// **What a write body asks of the log.**
#[async_trait]
pub trait WritePort: ClaimsLender + crate::log::projection::FamilyLender {
    /// Lend the request ledger held beside the claims State. A claims-only
    /// fixture cannot answer a ledger read.
    fn read_ledger(&self, _read: &mut dyn FnMut(&crate::request::events::State)) -> bool {
        false
    }

    /// Bring the State level with the log when an earlier commit's outcome was not
    /// known, so the write is decided over what the log holds.
    async fn settle(&self) -> Result<(), MemoryError>;

    /// **Whether a verb that commits through this port has to run in the writer's
    /// queue.** A port over the store's own log commits from inside the writer's job
    /// and refuses a write made outside one; a port over a log of its own does not.
    fn needs_the_writer(&self) -> bool {
        false
    }

    /// **Commit one write as one append.** The ledger events, the event that spends
    /// the id of the call and the claims events are one batch: the log holds all of
    /// it or none. `receipt` is the call's reservation and what the write landed; the
    /// port builds the spend event over the State the batch is sealed on, and says
    /// how it went to the reservation. A commit whose outcome is not known answers
    /// [`MemoryError::Indeterminate`] and leaves the next write to settle first, so a
    /// resend finds the id; a log that another writer moved, or an id that is spent,
    /// answers [`MemoryError::Conflict`], and the caller decides the write again.
    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), MemoryError>;

    /// **What an app's attempt was spent on**, when it was: the digest of the body it
    /// landed with and the receipt of what it wrote. A receipt the ledger holds and
    /// cannot be read is the store's, not a miss.
    fn app_attempt(
        &self,
        key: &crate::request::events::AppKey,
    ) -> Result<Option<(String, crate::app::AppReceipt)>, MemoryError>;
}
