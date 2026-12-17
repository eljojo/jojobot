//! Test-only items moved out of the product file; compiled only where the file's gate is on.

/// Whether any token is still in `text`: a token that reached a reader is a
/// number that was never filled.
pub(crate) fn unfilled(text: &str) -> bool {
    text.contains("{{lease}}")
        || text.contains("{{renewal}}")
        || text.contains("{{offer}}")
        || text.contains("{{code}}")
        || text.contains("{{wrap}}")
}
