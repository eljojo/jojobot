//! The spend hook used by the remaining fake mail and session rails.

use super::Reservation;

/// The ledger a fake mail or run write spends into.
#[async_trait::async_trait]
pub trait SpendRequests: Send + Sync {
    /// Spend the reservation in the same step as the store's write.
    async fn spend(
        &self,
        reservation: Reservation,
        landed: String,
    ) -> Result<(), crate::memory::MemoryError>;
    /// Take the rule refusal from a failed spend.
    fn take_refusal(&self) -> Option<String>;
}
