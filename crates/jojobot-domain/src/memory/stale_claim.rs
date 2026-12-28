//! **The refusals of an edit whose claim has moved on**, stated once for every
//! store, by the revision of the claim.

use super::*;

/// **The refusal of an edit made against a revision the claim has moved past**,
/// or nothing when the edit names no revision or names the one the claim is at.
///
/// `current` is the number of writes the claim holds, counted by the store in
/// the transaction that would append the next one. Both stores call this, so
/// the rule is stated once.
pub fn refuses_a_stale_revision(
    address: &FactAddress,
    expected: Option<usize>,
    current: usize,
) -> Option<MemoryError> {
    expected
        .filter(|expected| *expected != current)
        .map(|expected| {
            let say = format!(
                "{address} is at revision {current}, and this edit was made against revision \
                 {expected}. Read the claim again with recall (history_record: \"{address}\") to \
                 see what changed, then send the edit again with expected_revision: {current} if \
                 it still stands"
            );
            decline("StaleRevision", address, say).into()
        })
}
