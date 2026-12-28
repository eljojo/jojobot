//! What only the cases call.

use super::*;

impl State {
    /// **What a read of the page would serve were `own` the caller's half**, joined
    /// as a read joins it, so a writer can measure what a boot will serve.
    pub fn composed_prose(&self, spelling: &str, own: &str) -> String {
        match self.resolve(spelling) {
            Some(object) if !self.supplied_prose(object).trim().is_empty() => {
                crate::memory::owned::extended(self.supplied_prose(object), own)
            }
            _ => own.trim().to_string(),
        }
    }
}
