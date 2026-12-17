//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Ledger {
    /// Whether the ledger holds anything for this session.
    pub(crate) fn knows(&self, sid: &str) -> bool {
        self.sessions.contains_key(sid)
    }
}
