//! **How the key writes of a merge are placed**: each side keeps its own ordinal
//! order, and the survivor wins when write moments are equal.

use super::{FactId, KeyWrite};

#[cfg(any(test, feature = "testing"))]
pub mod testing;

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
