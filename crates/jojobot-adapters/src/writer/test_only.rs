//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Writer {
    pub(crate) async fn fence_contended(&self) {
        self.0.contended.notified().await;
    }

    /// A probe that does not keep the owner alive: it says whether some writer
    /// clone, and so the queue, still exists.
    pub(crate) fn alive_probe(&self) -> impl Fn() -> bool + use<> {
        let weak = Arc::downgrade(&self.0);
        move || weak.strong_count() > 0
    }

    pub(crate) fn has_native_connection(&self) -> bool {
        self.0.sql.get().is_some()
    }

    pub(crate) fn hold_publication(&self) -> std::sync::MutexGuard<'_, Vec<publish::Change>> {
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
