//! What only the cases ask of the writer.

use super::*;

impl Writer {
    /// Wait for the writes accepted so far.
    pub async fn drain(&self) {
        self.queued(Box::pin(async {})).await;
    }

    /// How many jobs the queue took so far.
    pub fn submitted_jobs(&self) -> usize {
        self.0.queued.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What `read` finds in the claims of the memory.
    pub fn read_claims<T>(&self, read: impl FnOnce(&jojobot_domain::log::claims::State) -> T) -> T {
        read(&self.now().claims)
    }

    /// The log beneath the memory.
    pub fn log(&self) -> Arc<dyn LogStore> {
        self.0.log.clone()
    }
}
