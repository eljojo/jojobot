//! **The read of the heartbeat home the fold asks of its store.** It is a method of
//! the store itself, so the fold needs no `Memory` for the store beneath it.

use super::*;

impl DoltMemory {
    /// The renewals the heartbeat home holds, of the role named or of every role.
    pub(crate) async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        self.lease_renewal_rows(only).await
    }
}
