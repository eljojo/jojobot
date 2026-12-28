//! The words of a text as the index holds them: cut at what is no letter or digit, in small
//! letters, and by their English stem, so a question in the singular finds the plural.

use std::ops::Range;

use rust_stemmers::{Algorithm, Stemmer};

/// The longest word that is kept. A longer one is no word anybody types.
const LONGEST: usize = 40;

/// Where each word of a text stands in it.
pub(super) fn spelled(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut from = None;
    let signs = text.char_indices().chain([(text.len(), ' ')]);
    signs.filter_map(move |(at, sign)| {
        if sign.is_alphanumeric() {
            from.get_or_insert(at);
            return None;
        }
        let from: usize = from.take()?;
        (at - from < LONGEST).then_some(from..at)
    })
}

pub(super) fn stem(spelling: &str) -> String {
    let stemmer = Stemmer::create(Algorithm::English);
    stemmer.stem(&spelling.to_lowercase()).into_owned()
}

/// Each word of a text, and where it stands in it.
pub(super) fn of(text: &str) -> impl Iterator<Item = (String, Range<usize>)> {
    spelled(text).map(|at| (stem(&text[at.clone()]), at))
}
