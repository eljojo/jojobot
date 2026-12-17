//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl PossibleSubject {
    /// A note of the given things, each with its ledger row, for a case that
    /// hands the owner a note without writing a claim.
    pub(crate) fn of(subject: &str, address: &str, things: &[(&str, &str)]) -> Self {
        PossibleSubject {
            subject: subject.to_string(),
            address: address.to_string(),
            things: things
                .iter()
                .map(|(handle, key)| NamedThing {
                    handle: handle.to_string(),
                    key: key.to_string(),
                })
                .collect(),
        }
    }
}
