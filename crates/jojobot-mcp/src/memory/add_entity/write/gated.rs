//! What the room harness reads of a creation. Compiled for tests and the `testing` feature.

use super::*;

impl Added {
    pub(crate) fn complete(&self) -> bool {
        !self.opened.failed
    }
}
