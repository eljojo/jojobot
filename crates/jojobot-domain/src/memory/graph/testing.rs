//! What only the cases call.

use super::*;

impl FieldFilter {
    /// The same filter asked of one record rather than of the thing.
    pub fn on_a_record(self) -> Self {
        FieldFilter {
            scope: Scope::Record,
            ..self
        }
    }
}
