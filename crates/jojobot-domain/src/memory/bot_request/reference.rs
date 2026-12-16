//! **The generation and spec rules read from row histories**: what the cases hold the
//! State's answers to. Never served.

use super::*;
use crate::memory::{FactId, FactStatus, FieldWrite};

/// **The highest generation ever written on a request**, read from the history
/// of its [`GENERATION`] key: every write, a retracted or archived claim's
/// included, because a number that was ever issued names a spec for good. A
/// clear, a value that is no number and a request that never held one count as
/// 0.
pub fn highest_generation_ever(writes: &[FieldWrite]) -> u64 {
    highest_number(writes.iter().map(|write| write.value.as_deref()))
}

/// **The spec a write leaves**: the spec `held` carries, with the spec keys the
/// write sets put in and the spec keys it clears taken out. A key set to a blank
/// value is a key taken off.
pub fn spec_after(
    held: &std::collections::BTreeMap<String, String>,
    written: &std::collections::BTreeMap<String, String>,
    cleared: &[String],
) -> std::collections::BTreeMap<String, String> {
    let mut spec = spec_of(held);
    for key in SPEC_KEYS {
        if cleared.iter().any(|gone| gone == key) {
            spec.remove(key);
        }
        if let Some(value) = written.get(key) {
            match value.trim() {
                "" => spec.remove(key),
                value => spec.insert(key.to_string(), value.to_string()),
            };
        }
    }
    spec
}

/// **The generation the fold holds once one claim is taken out**: the newest
/// active write of [`GENERATION`] other than `withdrawn`, or 0 when no claim
/// holds a number that parses. Read from the history of the key, as
/// [`spec_withdrawing`] reads the spec.
pub fn generation_withdrawing(writes: &[FieldWrite], withdrawn: Option<&FactId>) -> u64 {
    writes
        .iter()
        .rfind(|write| write.status == FactStatus::Active && withdrawn != Some(&write.fact.local))
        .and_then(|write| write.value.as_deref()?.trim().parse().ok())
        .unwrap_or(0)
}

/// **The spec the history of the spec keys holds once one claim is taken out.**
/// Each spec key reads its newest write among the active claims other than
/// `withdrawn`; a clear, or a blank value, leaves the key off. This is the fold
/// of a withdrawal as the store will leave it, read before the act so the number
/// it makes can be written with it.
pub fn spec_withdrawing(
    history: &std::collections::BTreeMap<String, Vec<FieldWrite>>,
    withdrawn: Option<&FactId>,
) -> std::collections::BTreeMap<String, String> {
    SPEC_KEYS
        .iter()
        .filter_map(|key| {
            let newest = history
                .get(*key)?
                .iter()
                .rfind(|write| {
                    write.status == FactStatus::Active && withdrawn != Some(&write.fact.local)
                })?
                .value
                .as_deref()?
                .trim();
            (!newest.is_empty()).then(|| (key.to_string(), newest.to_string()))
        })
        .collect()
}
