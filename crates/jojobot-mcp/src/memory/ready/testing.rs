//! Test-only items moved out of the product file; compiled only where the file's gate is on.

/// **The words a blocker and its reason are written in**, as an answer carries
/// them. The skills teach these by name, so the case below holds the list to
/// what an answer really says, and the skills' case holds the teaching to the
/// list.
pub(crate) const BLOCKER_WORDS: &[&str] = &[
    "dependency",
    "waiting_on",
    "finished",
    "archived",
    "unfinished",
    "dangling",
    "unmapped_status",
    "never",
];
