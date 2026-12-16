//! The change a case makes when it is about neither who nor when.

use super::Acting;
use jiff::Timestamp;

impl Acting<'_> {
    /// **A change by nobody in particular, at the start of time.** For a case
    /// that is about something other than who moved a message or when.
    pub fn anyone_anytime() -> Self {
        Acting::unnamed(Timestamp::UNIX_EPOCH)
    }
}
