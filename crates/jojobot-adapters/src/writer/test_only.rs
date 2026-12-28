//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Writer {
    pub(crate) async fn fence_contended(&self) {
        self.0.contended.notified().await;
    }

    pub(crate) fn has_native_connection(&self) -> bool {
        self.0.sql.get().is_some()
    }

    pub(crate) fn hold_publication(
        &self,
    ) -> std::sync::MutexGuard<'_, Vec<Arc<crate::replica::StoredBatch>>> {
        self.0.publication.pending.lock().expect("pending lock")
    }

    /// The write verbs over this writer's ledgers, run in its queue, with no home and no
    /// layer after them.
    pub(crate) fn writes(
        &self,
        clock: jojobot_domain::clock::Clock,
    ) -> jojobot_domain::log::claims::Writes {
        jojobot_domain::log::claims::Writes::over_log(self.family_port(), clock)
            .serialised_by(self.serial())
    }
}
