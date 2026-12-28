//! What only the cases call.

use super::*;

impl State {
    /// **The objects a thing points at now.**
    pub fn links_from(&self, subject: &ObjectId) -> BTreeSet<ObjectId> {
        self.indexes
            .links_out
            .get(self.survivor(subject))
            .cloned()
            .unwrap_or_default()
    }

    /// **Whether a claim ever held `number` under `key` in `container`**, one
    /// that stands, one taken back, or one on a member since archived. A
    /// claim counts by its newest write of the key: an earlier wording it was
    /// edited away from never held the number.
    pub fn number_issued(&self, container: &ObjectId, key: &str, number: u64) -> bool {
        self.indexes
            .issued
            .contains(&(self.survivor(container).clone(), key.to_string(), number))
    }
}
