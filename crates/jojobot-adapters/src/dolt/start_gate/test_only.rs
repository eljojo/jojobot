//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Gate {
    /// The most starts that were in flight together since the gate was made.
    pub(crate) fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}
