//! Test-only handles on the named lessons: the macros stay beside the text.

/// [`stale_after_clause!`] as a value, for a test to name.
pub(crate) const STALE_AFTER_CLAUSE: &str = stale_after_clause!();
/// [`happened_at_clause!`] as a value, for a test to name.
pub(crate) const HAPPENED_AT_CLAUSE: &str = happened_at_clause!();
pub(crate) const CLAIM_CHANGE_RULE: &str = claim_change_rule!();
