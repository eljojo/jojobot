//! **The newest write that counts as a change of a thing**, in the Dolt store.
//!
//! The decision is the domain's ([`jojobot_domain::memory::review::counts_as_a_change`]):
//! jojobot's own bookkeeping, the record of the release notes a bot was told,
//! is not a change. This reads the rows that decision is asked of.

use super::*;

impl DoltMemory {}
