//! **What a text holds, and where a mention in it ends.**

use std::collections::BTreeSet;

use super::{Attempt, handle_at, named};
use crate::memory::{Entity, EntityId};

#[cfg(test)]
mod address_tests;

#[cfg(any(test, feature = "testing"))]
#[path = "roster/reference_tests.rs"]
mod reference;
#[cfg(any(test, feature = "testing"))]
pub use reference::{render_roster, roster_for_whole};

/// **The numbered segments after a slug, and where they end.** A numbered
/// member's address ends in a slash and its number (`recall` takes
/// `<collection>/<N>` as a subject), and a member that numbers its own members
/// makes a chain, `<collection>/<N>/<M>`. The slug ends at the first slash, so
/// without this the collection was linked and `/N` stayed behind as words: a link
/// to the wrong thing that reads as the right one.
///
/// **A number is read only when its digits end the segment**: letters or a hyphen
/// after them make `/2abc` the words that follow the collection, never member 2.
/// The chain stops at the first segment that is no number, and what it read
/// before stays, so a whole chain is one address and is never cut at its first
/// number.
pub(super) fn number_chain(text: &str, after: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    let (mut numbers, mut end) = (String::new(), after);
    while bytes.get(end) == Some(&b'/') {
        let digits = super::run_of(text, end + 1, |b| b.is_ascii_digit());
        let stop = end + 1 + digits.len();
        if digits.is_empty() || bytes.get(stop).is_some_and(|b| super::is_slug_byte(*b)) {
            break;
        }
        numbers.push_str(&text[end..stop]);
        end = stop;
    }
    (numbers, end)
}

/// **Each adjacent pair of texts, joined the way a claim's content and details are.**
/// A claim's words are read as one text, so what is code, and a handle outside it, can
/// differ from either read alone. Every walk that gathers names from texts reads these
/// pairs too, so what a gather asks for and what a fallback finds are the same names;
/// a name only one reading finds is asked for and harms none.
fn joined_pairs(texts: &[&str]) -> Vec<String> {
    texts
        .windows(2)
        .filter_map(|pair| super::words_joined(pair[0], Some(pair[1])))
        .collect()
}

/// The badges and the handles some texts name.
pub type NamedIn = (BTreeSet<String>, BTreeSet<EntityId>);

/// **What a set of texts holds**: the badge of every stored mark, read wherever it sits
/// (the mark is jojobot's own), and every handle written outside code, typed after an
/// at sign, a numbered address included.
pub fn named_in_texts(kinds: &crate::memory::kinds::KindSet, texts: &[&str]) -> NamedIn {
    let (mut badges, mut handles) = NamedIn::default();
    let joined = joined_pairs(texts);
    for text in texts
        .iter()
        .copied()
        .chain(joined.iter().map(String::as_str))
    {
        for (at, _) in text.match_indices(super::MARK) {
            let badge = super::run_of(text, at + super::MARK.len(), super::is_badge_byte);
            if !badge.is_empty() {
                badges.insert(badge.to_string());
            }
        }
        for handle in named(kinds, text) {
            // A slash and digits that are no whole number (a leading zero, a number too
            // long to count) end the mention at the slash, so the render reads the
            // collection before it: that is named too.
            if crate::memory::numbered::numbered_handle(&handle).is_none()
                && let Some((collection, _)) = handle.as_str().rsplit_once('/')
            {
                handles.insert(EntityId(collection.to_string()));
            }
            handles.insert(handle);
        }
    }
    (badges, handles)
}

/// The id a collection that numbers its members enters the roster under, beside
/// its members. It holds no badge, so it links nothing.
fn numbering_marker(collection: &EntityId) -> EntityId {
    EntityId(format!("{collection}/#"))
}

/// Whether `/N` after `collection` is a member address where `holds` answers for
/// the roster: it holds the member, or says the collection numbers.
fn numbers(address: &EntityId, collection: &EntityId, holds: &dyn Fn(&EntityId) -> bool) -> bool {
    holds(address) || holds(&numbering_marker(collection))
}

/// [`handle_at`], reading `/N` as a member address only where `holds` says the
/// collection numbers. A page holds no roster and asks with `|_| true`: a whole
/// number is then an address it links to the collection, and digits that are no
/// number still end the mention at the slash. Anywhere else the mention ends at the slash and `/N`
/// stays words, as before numbered addresses existed.
pub(super) fn mention_among(
    kinds: &crate::memory::kinds::KindSet,
    text: &str,
    at: usize,
    holds: &dyn Fn(&EntityId) -> bool,
) -> Attempt {
    match handle_at(kinds, text, at) {
        Attempt::Mention(handle, end) => {
            // A slash and digits no whole number (a leading zero, a number too
            // long to count) is no address at all: the mention ends at the slash.
            let (collection, address) = match crate::memory::numbered::numbered_handle(&handle) {
                Some((collection, _)) => {
                    let address = numbers(&handle, &collection, holds);
                    (collection, address)
                }
                None => match handle.as_str().rsplit_once('/') {
                    Some((collection, _)) => (EntityId(collection.to_string()), false),
                    None => return Attempt::Mention(handle, end),
                },
            };
            match address {
                true => Attempt::Mention(handle, end),
                false => {
                    let end = end - (handle.as_str().len() - collection.as_str().len());
                    Attempt::Mention(collection, end)
                }
            }
        }
        other => other,
    }
}

/// [`mention_among`] over a roster.
pub(super) fn mention_at<N: super::Named + ?Sized>(
    kinds: &crate::memory::kinds::KindSet,
    text: &str,
    at: usize,
    known: &N,
) -> Attempt {
    mention_among(kinds, text, at, &|id| known.holds(id))
}

/// **The entities a claim's served words name**, for a walk over the graph. The
/// graph holds no numbered address and no marker, so `/N` after a handle is words
/// there and the mention is the thing.
pub fn served_names(
    kinds: &crate::memory::kinds::KindSet,
    content: &str,
    details: Option<&str>,
) -> Vec<EntityId> {
    super::named_words(kinds, content, details, &|_| false)
}
