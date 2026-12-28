//! What only the cases call.

use super::*;

/// **A right no code knows is refused**, not accepted and ignored. `instance`
/// is the words the instance added; one of them is known, and grants nothing
/// until code gives it behaviour.
pub fn refuses_unknown_right(right: &str, instance: &[String]) -> Option<MemoryError> {
    let known = |word: &str| SHIPPED_RIGHTS.contains(&word) || instance.iter().any(|w| w == word);
    (!known(right)).then(|| MemoryError::UnknownRight {
        right: right.to_string(),
        known: SHIPPED_RIGHTS
            .iter()
            .map(|word| word.to_string())
            .chain(instance.iter().cloned())
            .collect(),
    })
}
