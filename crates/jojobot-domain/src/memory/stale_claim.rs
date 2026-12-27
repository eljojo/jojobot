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
        .map(|expected| MemoryError::StaleRevision {
            address: address.to_string(),
            expected,
            current,
        })
}
