//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// A note of the given things, each with its lesson, for a case that hands delivery a note
/// without writing a claim.
pub(crate) fn note_of(things: &[(&str, &str)]) -> Layer {
    let names: Vec<_> = things.iter().map(|(thing, _)| *thing).collect();
    let words = format!("These words also name {}.", names.join(", "));
    let mut note = Layer::note("possible_subject_note", words).weighing(Weight::Suggestion);
    note.lessons = things
        .iter()
        .map(|(_, lesson)| lesson.to_string())
        .collect();
    note
}
