//! What only the cases call.

use super::*;

impl Schedule {
    /// **Has this rhythm gone quiet as of `as_of`** — due on that day or
    /// before it. The day it falls due is a day it is due, not the day after.
    pub fn overdue_on(&self, as_of: Date) -> bool {
        self.due_on() <= as_of
    }
}
