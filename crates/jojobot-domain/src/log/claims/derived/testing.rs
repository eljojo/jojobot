//! What only the cases call.

use super::*;
use crate::memory::EntityKind;

impl State {
    /// **The things a browse offers whose handle names `token` as their kind**: not
    /// archived, not folded into another, wearing a handle of a kind the process knows.
    /// **The kind is asked here and not when the thing is applied**: an import writes
    /// things before the boot declares their kinds, and nothing lists them again.
    pub fn things_of_kind(&self, token: &str) -> impl Iterator<Item = &ObjectId> + '_ {
        EntityKind::from_token(token)
            .and_then(|_| self.derived.by_kind.get(token))
            .into_iter()
            .flatten()
    }
}
