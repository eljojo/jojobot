//! Contracts on the text this verb serves.

use crate::served::corpus::{argument_description, tool_description};
use crate::served::teaches::{Pin, Place, check};

const MERGE_THOUGHT_CEILING: Pin = Pin::new(
    Place::Argument("merge_entities", "duplicate"),
    &["thought_capacity", "thought_body_cap", "clear_fields"],
    "Merging into the caller bot names its thought ceilings and repair route.",
);

const MERGED_NAMES: Pin = Pin::new(
    Place::Tool("merge_entities"),
    &["`foldedNames`"],
    "A caller can find the names retained from the duplicate.",
);

/// **A merge that carries `record_capacity` onto a thread is judged as writing
/// it**, and the survivor argument says whose licence that is. The description
/// stays inside the 2,000 characters a verb description is held to.
#[test]
fn merge_entities_names_the_record_capacity_licence_within_its_cap() {
    let survivor = argument_description("merge_entities", "survivor");
    assert!(
        survivor.contains("record_capacity"),
        "the survivor argument does not name record_capacity: {survivor}"
    );
    // The licence is its own clause: who may carry the ceiling by merging and
    // who may not. The clause before it names the thread too, so a bare word of
    // the kind would pass with the licence deleted. It is the clause that names the
    // thread's writers and says what a merge lets them do.
    assert!(
        survivor
            .split(['.', ':', ';'])
            .any(|clause| clause.contains("writers") && clause.contains("merging")),
        "the survivor argument does not say whose licence a carried record_capacity needs: {survivor}"
    );
    let description = tool_description("merge_entities");
    assert!(
        description.chars().count() <= 2000,
        "merge_entities' description is {} characters",
        description.chars().count()
    );
}

#[test]
fn teaching_pins() {
    check(&[
        (stringify!(MERGE_THOUGHT_CEILING), MERGE_THOUGHT_CEILING),
        (stringify!(MERGED_NAMES), MERGED_NAMES),
    ]);
}
