//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl FullTextIndex {
    /// The handle this index reads the State through.
    pub(crate) fn reads(&self) -> &Reads {
        &self.reads
    }

    /// **An index over a State that holds nothing**, for a case about mail or runs. It holds
    /// that State whole.
    pub fn open() -> Result<Self, MemoryError> {
        let index = Self::over(
            jojobot_domain::log::claims::Reads::new(
                Arc::new(std::sync::Mutex::new(
                    jojobot_domain::log::claims::State::default(),
                )),
                Arc::new(|| Ok(())),
            ),
            crate::writer::Writer::default(),
        )?;
        index
            .memory_loaded
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(index)
    }

    /// **Fail the Nth call to `add_document` (0-indexed), instead of letting
    /// it reach tantivy.** Test-only — reached only from a test or the
    /// `testing` feature, never from production code. Checked from inside
    /// [`Settling::put`], on the real write path, so a real caller's real
    /// staging-then-commit order runs under the injected failure.
    pub fn fail_add_document_at(&self, n: usize) {
        *self
            .write_fault
            .fail_add_document_at
            .write()
            .expect("write fault poisoned") = Some(n);
    }

    /// **Fail the next `commit`, once.** Test-only, see
    /// [`fail_add_document_at`](Self::fail_add_document_at).
    pub fn fail_next_commit(&self) {
        self.write_fault
            .fail_commit
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// **Fail the next `reload`, once.** Test-only, see
    /// [`fail_add_document_at`](Self::fail_add_document_at).
    pub fn fail_next_reload(&self) {
        self.write_fault
            .fail_reload
            .store(true, std::sync::atomic::Ordering::Release);
    }
}
