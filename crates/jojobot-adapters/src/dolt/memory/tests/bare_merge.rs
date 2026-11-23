//! **A merge on a store with no writer is refused.** The decision of a merge is made
//! over the claims State the writer holds, so a store with no writer seam has nothing
//! to decide it over.

use super::*;
use jojobot_domain::memory::MemoryError;

/// **A merge on a store with no writer seam is a store refusal.** The answer is a
/// store error, which is a refusal and neither a panic nor a merge.
#[test]
fn a_merge_with_no_writer_seam_is_a_store_refusal() {
    assert!(matches!(
        merge_needs_the_writer_seam(),
        MemoryError::Store(_)
    ));
}
