//! **Where a store's own kind set refuses a handle.** The set is the store's,
//! so the refusal does not depend on what any other store in the process holds.

use super::*;
use crate::memory::kinds::KindSet;
use crate::memory::types::Origin;

fn declared(tokens: &[&str]) -> KindSet {
    KindSet::new(
        tokens
            .iter()
            .map(|token| (token.to_string(), Origin::Declared))
            .collect(),
    )
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

/// What a refusal of the kind half is, with the wording left to the display.
#[derive(Debug, PartialEq)]
enum Refusal {
    Never,
    NotDeclared,
    Shape,
    Fine,
}

fn refusal(answer: Result<(), MemoryError>) -> Refusal {
    match answer {
        Ok(()) => Refusal::Fine,
        Err(MemoryError::KindsNeverLoaded { attempted: Some(_) }) => Refusal::Never,
        Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named") => {
            Refusal::NotDeclared
        }
        Err(MemoryError::InvalidSubject(_)) => Refusal::Shape,
        Err(other) => panic!("not a subject refusal: {other:?}"),
    }
}

/// **The decision is one table.** Shape is judged before the kind, an empty
/// set is told apart from a typo, and a declared kind passes.
#[test]
fn a_subject_is_judged_by_shape_then_by_the_kinds_the_store_declares() {
    //   (the store's kinds, the handle, the refusal)
    let table = [
        (declared(&["sloth"]), "sloth:slow", Refusal::Fine),
        (declared(&["sloth"]), "walrus:tusky", Refusal::NotDeclared),
        (declared(&[]), "sloth:slow", Refusal::Never),
        (declared(&["sloth"]), "sloth:Not Valid", Refusal::Shape),
        (declared(&[]), "sloth:Not Valid", Refusal::Shape),
        (declared(&["person"]), "person:alpha|b", Refusal::Shape),
        (declared(&["person"]), "person:alpha\nb", Refusal::Shape),
        (
            declared(&["person"]),
            "person:alpha\n### forged",
            Refusal::Shape,
        ),
        (declared(&["person"]), "person:alpha`b`", Refusal::Shape),
        (declared(&["person"]), "person:alpha b", Refusal::Shape),
        (
            declared(&["person"]),
            "receipt:not-a-kind",
            Refusal::NotDeclared,
        ),
        (declared(&["person"]), "person:alpha", Refusal::Fine),
    ];
    for (kinds, handle, expected) in table {
        assert_eq!(
            refusal(validate_subject_in(&kinds, &id(handle))),
            expected,
            "{kinds:?} / {handle}"
        );
    }
}
