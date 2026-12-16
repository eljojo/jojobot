//! **How the key writes of a merge are placed**: each side keeps its own ordinal
//! order, and the survivor wins when write moments are equal.

use super::{FactId, KeyWrite};

/// **One merge, as the merge events keep it.**
pub struct MergeStep {
    pub merge_no: i64,
    pub folded: String,
    pub survivor: String,
    /// For each claim the merge gave a new id: the id it had, to the id it was given.
    pub claims: std::collections::HashMap<String, String>,
}

/// **A field write a read can place among another thing's writes.**
pub trait ServedWrite: Clone {
    /// The key, the write's place in that key's order, the moment the store took
    /// it in and the id of the claim that carried it.
    fn at(&self) -> (&str, i64, Option<jiff::Timestamp>, &str);
    /// Give the write its place in the key's order and, when it came from a
    /// folded thing, the id its claim wears on the survivor.
    fn place(&mut self, ordinal: i64, fact: Option<&str>);
}

impl ServedWrite for KeyWrite {
    fn at(&self) -> (&str, i64, Option<jiff::Timestamp>, &str) {
        let fact = self.fact.as_str();
        (&self.key, self.ordinal as i64, self.written_at, fact)
    }
    fn place(&mut self, ordinal: i64, fact: Option<&str>) {
        self.ordinal = ordinal as u64;
        if let Some(fact) = fact {
            self.fact = FactId(fact.to_string());
        }
    }
}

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

/// Which thing a write came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Folded,
    Survivor,
}

/// **Two histories of one key, interleaved oldest first.**
///
/// Each side is already in the order it was written, and that order is kept:
/// the two are merged, not sorted, so a clock that stepped back inside one
/// thing's history cannot reorder it. A write with no stamp is older than every
/// stamped one. **On a tie the survivor's write comes after the duplicate's,
/// two unstamped writes included**, so the survivor wins: it is the thing kept.
pub fn interleave<T: ServedWrite>(folded: Vec<T>, survivor: Vec<T>) -> Vec<(Side, T)> {
    let (mut theirs, mut ours) = (
        folded.into_iter().peekable(),
        survivor.into_iter().peekable(),
    );
    let mut merged = Vec::new();
    loop {
        let side = match (theirs.peek(), ours.peek()) {
            (Some(their), Some(our)) if their.at().2 <= our.at().2 => Side::Folded,
            (Some(_), Some(_)) | (None, Some(_)) => Side::Survivor,
            (Some(_), None) => Side::Folded,
            (None, None) => return merged,
        };
        let next = match side {
            Side::Folded => theirs.next(),
            Side::Survivor => ours.next(),
        };
        merged.push((side, next.expect("peeked")));
    }
}

#[cfg(test)]
mod table_tests;
