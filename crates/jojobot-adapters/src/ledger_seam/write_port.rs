//! **The seam as the port a write body commits through.** A body in
//! [`Writes`](jojobot_domain::log::claims::Writes) reads the State the seam holds,
//! settles it when an earlier commit's outcome was not known, and submits its batch;
//! this is the one place that turns the seam's answers into the memory errors a
//! caller already handles.

use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, State, WritePort};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::LedgerEvent;

use super::Seam;
use crate::ledger_log::LedgerError;

/// A seam, as the port a write commits through.
// TEMPORARY(9.3.5): the cases build it until the writer and the test harness hand one
// to the handle.
#[allow(dead_code)]
pub(crate) struct SeamPort(pub(crate) Arc<Seam>);

impl ClaimsLender for SeamPort {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        self.0.lend(read)
    }
}

/// **A ledger error as the memory error a caller handles**: an append whose outcome
/// is not known is indeterminate and one the log moved under is a conflict; the rest
/// is the store.
#[allow(dead_code)]
fn memory_error(error: LedgerError) -> MemoryError {
    match error {
        LedgerError::Indeterminate => MemoryError::Indeterminate,
        LedgerError::Conflict => MemoryError::Conflict,
        other => MemoryError::Store(other.to_string()),
    }
}

#[async_trait]
impl WritePort for SeamPort {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.0.settle().await.map_err(memory_error)?;
        self.0.settle_claims().await.map_err(memory_error)
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), MemoryError> {
        self.0
            .submit_with(receipt, ledger, claims, at)
            .await
            .map_err(memory_error)
    }
}
