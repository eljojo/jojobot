//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl TokenSaving {
    pub(crate) fn with_composition_counter(
        mut self,
        counter: Option<&'static std::sync::atomic::AtomicUsize>,
    ) -> Self {
        self.compositions = counter;
        self
    }
    /// The setting a caller who turned token saving on is served under.
    pub(crate) fn on() -> Self {
        Self::with_budget(crate::answer::compose::Budget::of_setting(true))
    }
    pub(crate) fn with_budget(budget: crate::answer::compose::Budget) -> Self {
        Self {
            budget,
            readable: true,
            compositions: None,
        }
    }
}
