//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Writer {
    /// Stage the unknown outcome and hold its coverage until the case clears it.
    /// A queued job may settle the real seam before the case reads the answer.
    pub fn set_behind(&self, behind: bool) {
        self.seam()
            .expect("the ledgers are open")
            .set_behind(behind);
        self.0.coverage_behind.store(behind, Ordering::SeqCst);
    }

    /// A writer whose ledgers are `seam`, for a case that opens the seam itself.
    pub(crate) fn holding(seam: Arc<crate::ledger_seam::Seam>) -> Self {
        let writer = Self::default();
        assert!(writer.0.seam.set(seam).is_ok(), "a new writer holds none");
        writer
    }

    /// Run one operation as the writer's job, as the served surface runs a verb, for
    /// a fixture that stands outside this crate.
    pub async fn run_as_a_job<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        self.run(work).await
    }

    /// Let a fixture observe queue admission without a timer.
    pub fn submitted_jobs(&self) -> u64 {
        self.0.submitted.load(Ordering::SeqCst)
    }
}
