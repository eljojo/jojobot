//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **The refusal as the call owner leaves it when it has nothing to add**: the mark
/// removed. The snapshot of every refusal shows this, because the mark is never
/// shipped.
pub(crate) fn unmarked(mut result: Answer) -> Answer {
    take_ended_key(&mut result);
    result
}
