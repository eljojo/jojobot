//! What only the cases call.

use super::*;
use crate::log::claims::import::MergeRow;

/// **Place writes by the merge ledger once**, for one survivor or a grouped read.
/// `held` has the stored writes of the survivor and of every key folded into it,
/// directly or through another; the survivor's entry comes out holding the writes
/// after each merge into it, in the order the merges were made.
pub fn apply_merges<T: ServedWrite>(
    held: &mut std::collections::HashMap<String, Vec<T>>,
    steps: &[&MergeRow],
) {
    for step in steps {
        let theirs = held.remove(&step.folded.0).unwrap_or_default();
        let ours = held.remove(&step.survivor.0).unwrap_or_default();
        let claims = step.claims.iter().cloned().collect();
        held.insert(step.survivor.0.clone(), merge_in(ours, theirs, &claims));
    }
}

/// **A merge's writes read as the merge puts them**: the folded thing's writes
/// of each key interleaved with the survivor's by the moment each was made
/// ([`interleave`], the one rule the merge moves rows by), numbered from one,
/// each carrying the id its claim wears on the survivor. A write of a claim the
/// merge did not map is left out, as the claim is.
pub fn merge_in<T: ServedWrite>(
    ours: Vec<T>,
    theirs: Vec<T>,
    claims: &std::collections::HashMap<String, String>,
) -> Vec<T> {
    let mut by_key: std::collections::BTreeMap<String, (Vec<T>, Vec<T>)> = Default::default();
    let theirs = theirs
        .into_iter()
        .filter(|write| claims.contains_key(write.at().3))
        .map(|write| (true, write));
    for (folded, write) in theirs.chain(ours.into_iter().map(|write| (false, write))) {
        let sides = by_key.entry(write.at().0.to_string()).or_default();
        match folded {
            true => sides.0.push(write),
            false => sides.1.push(write),
        }
    }
    let mut merged = Vec::new();
    for (mut theirs, mut ours) in by_key.into_values() {
        theirs.sort_by_key(|write| write.at().1);
        ours.sort_by_key(|write| write.at().1);
        if theirs.is_empty() {
            merged.extend(ours);
            continue;
        }
        for (place, (side, mut write)) in interleave(theirs, ours).into_iter().enumerate() {
            let fact = (side == Side::Folded)
                .then(|| claims.get(write.at().3).cloned())
                .flatten();
            write.place(place as i64 + 1, fact.as_deref());
            merged.push(write);
        }
    }
    merged
}
