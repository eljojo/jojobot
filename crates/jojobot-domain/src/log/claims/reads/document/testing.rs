//! What only the cases call.

use super::*;
use crate::memory::FactAddress;

impl State {
    /// **The writes of each claim a merge left on the thing's object and no read
    /// serves as its own**, by the address the folded thing's own handle gives the
    /// claim. One chain for each such claim and nothing else built.
    pub fn unmapped_chains_of(&self, object: &ObjectId) -> HashMap<FactAddress, Vec<ClaimWrite>> {
        let subject = self.survivor(object);
        self.records_homed_on(subject)
            .into_iter()
            .filter_map(|record| Some((record, self.records.get(record)?)))
            .filter(|(_, held)| held.claim.home != *subject)
            .map(|(record, held)| {
                let address = FactAddress::new(
                    self.handle_worn_by(&held.claim.home),
                    FactId(held.claim.label.clone()),
                );
                (address, self.chain_of(record))
            })
            .collect()
    }
}
