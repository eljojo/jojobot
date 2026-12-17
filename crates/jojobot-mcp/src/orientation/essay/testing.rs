//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **The whole essay, core and remainder joined** — test-only. Production
/// never wants this: the floor always serves the core, and the remainder is
/// ranked against what is left, so the two are never concatenated outside a
/// test that means to check the text a session reads when nothing cut it.
pub(crate) fn orientation() -> String {
    format!(
        "{}{}",
        ORIENTATION_CORE.as_str(),
        ORIENTATION_REMAINDER.as_str()
    )
}
