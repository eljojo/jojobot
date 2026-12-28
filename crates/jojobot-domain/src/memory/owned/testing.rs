//! What only the cases call.

use super::*;

impl Provision {
    /// **Say which handle this record was first supplied under**, for a record a
    /// later build renamed. The log keeps one identity for it: the old address is
    /// retired and the new one bound. A record never renamed names nothing here.
    pub fn first_supplied_as(mut self, handle: impl Into<String>) -> Self {
        if let Supplies::Record { first_handle, .. } = &mut self.supplies {
            *first_handle = Some(handle.into());
        }
        self
    }
}
