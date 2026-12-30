//! What a refusal has to say whatever its wording: who may make the write, and the way on.

use crate::memory::document::refuses_a_merge_of_a_document_and_a_thing;
use crate::memory::licensing::key_not_yours;
use crate::memory::room::{CAP_IS_DELIBERATE, room_is_full, thought_too_long};
use crate::memory::{
    EntityId, FactId, MemoryError, THOUGHT_AGES_AFTER_RUNS, THOUGHT_BODY_CAP, THOUGHT_CAPACITY,
};
use crate::testing::build_fact;

fn handle(text: &str) -> EntityId {
    EntityId(text.into())
}

/// **A ceiling on thoughts is there on purpose, and its refusal says when to ask for a change.**
/// `rule_seats` has the same guard and is told no such thing.
#[test]
fn only_a_ceiling_on_thoughts_is_told_when_it_may_change() {
    let gamma = handle("bot:gamma");
    let told = |key: &str| {
        let refused = key_not_yours(&gamma, key, &[], "another bot may");
        refused.to_string().contains("the job of 'bot:gamma'")
    };
    for key in [THOUGHT_CAPACITY, THOUGHT_BODY_CAP, THOUGHT_AGES_AFTER_RUNS] {
        assert!(told(key), "{key}");
    }
    assert!(!told("rule_seats"));
}

/// **A document merged with a thing is told how to bring the two together by hand**, whichever
/// side would have been folded.
#[test]
fn a_document_merged_with_a_thing_is_told_the_way_by_hand() {
    let (document, thing) = (handle("document:alpha"), handle("thing:handcart"));
    let refused = refuses_a_merge_of_a_document_and_a_thing(&document, &thing);
    let said = refused.expect("a refusal").to_string();
    let other = refuses_a_merge_of_a_document_and_a_thing(&thing, &document);
    assert_eq!(said, other.expect("a refusal").to_string());
    for word in ["read_document", "put_document", "archive_entity", "capture"] {
        assert!(said.contains(word), "{word}: {said}");
    }
}

/// **A thought over its cap is moved and never compressed**: the substance goes onto the thing it
/// points at. The cap is said to be there on purpose.
#[test]
fn a_thought_over_its_cap_is_told_to_move_its_substance() {
    let said = thought_too_long(&handle("bot:gamma"), 6, 5).to_string();
    for word in ["onto the thing it points at", "archive", CAP_IS_DELIBERATE] {
        assert!(said.contains(word), "{word}: {said}");
    }
}

/// **A full room says its size is deliberate and names the moves that work in it.** A room of
/// size nought has nothing to give up, so it is told that its capacity has to move first.
#[test]
fn a_full_room_names_the_moves_that_work_in_it() {
    let said = |live: usize, capacity, edit, borrow| {
        let gamma = handle("bot:gamma");
        let thought = build_fact(
            FactId("f1".into()),
            gamma.clone(),
            "a thought",
            jiff::civil::date(2026, 4, 10),
        );
        let refused = room_is_full(&gamma, vec![thought; live], capacity, 0, edit, borrow);
        MemoryError::from(refused).to_string()
    };
    //   (live, capacity, an edit, a borrow sent, what it says, what it does not)
    let rows = [
        (
            3,
            3,
            false,
            false,
            &["deliberate", "drop", "borrow", "go unwritten"][..],
            &["Archive"][..],
        ),
        (
            4,
            3,
            false,
            false,
            &["deliberate", "Archive 2"],
            &["borrow", "naming drop"],
        ),
        (
            4,
            3,
            false,
            true,
            &["deliberate", "Archive 2", "borrow is not on offer"],
            &["borrow: true", "naming drop"],
        ),
        (
            3,
            3,
            true,
            false,
            &["deliberate", "Archive 1", "through capture"],
            &["naming drop"],
        ),
        (
            0,
            0,
            false,
            false,
            &["thought_capacity above 0"],
            &["deliberate", "naming drop"],
        ),
    ];
    for (live, capacity, edit, borrow, says, never) in rows {
        let said = said(live, capacity, edit, borrow);
        for word in says {
            assert!(said.contains(word), "{live} of {capacity}, {word}: {said}");
        }
        for word in never {
            assert!(
                !said.contains(word),
                "{live} of {capacity} says {word}: {said}"
            );
        }
    }
}
