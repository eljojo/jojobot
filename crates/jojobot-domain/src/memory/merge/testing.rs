//! What only the cases call.

use super::*;

/// **Place writes by the merge ledger once**, for one survivor or a grouped read.
/// `held` has the stored writes of the survivor and of every key folded into it,
/// directly or through another; the survivor's entry comes out holding the writes
/// after each merge into it, in the order the merges were made.
pub fn apply_merges<T: ServedWrite>(
    held: &mut std::collections::HashMap<String, Vec<T>>,
    steps: &[MergeStep],
) {
    for step in steps {
        let theirs = held.remove(&step.folded).unwrap_or_default();
        let ours = held.remove(&step.survivor).unwrap_or_default();
        held.insert(step.survivor.clone(), merge_in(ours, theirs, &step.claims));
    }
}
