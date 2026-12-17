//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl RoleRenewals {
    /// Wait until no renewal is running. For cases that read the lease after a
    /// poll.
    pub(crate) async fn settled(&self) {
        loop {
            let ended = self.ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if self
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
            {
                return;
            }
            ended.await;
        }
    }
}
