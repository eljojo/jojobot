//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl SessionRegistry {
    pub(crate) fn note_values(
        &self,
        name: &str,
        values: Vec<(crate::seen::Held, crate::seen::PartValues)>,
    ) {
        if values.is_empty() || !self.holds(name) {
            return;
        }
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .hold_values(name, values);
    }

    pub(crate) fn values_by(
        &self,
        name: &str,
    ) -> std::collections::HashMap<crate::seen::Held, crate::seen::PartValues> {
        self.seen
            .lock()
            .expect("the seen ledger is poisoned")
            .values_by(name)
    }
}
