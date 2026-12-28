//! What a refusal has to say whatever its wording: who may make the write, and the way on.

use std::collections::BTreeMap;

use crate::memory::document::refuses_a_merge_of_a_document_and_a_thing;
use crate::memory::licensing::key_not_yours;
use crate::memory::room::{CAP_IS_DELIBERATE, refuses_thought_over_cap, room_is_full};
use crate::memory::{
    EntityId, FactId, Lineage, MayWrite, MemoryError, THOUGHT_AGES_AFTER_RUNS, THOUGHT_BODY_CAP,
    THOUGHT_CAPACITY, refuses_merge_carrying,
};
use crate::testing::build_fact;

fn handle(text: &str) -> EntityId {
    EntityId(text.into())
}

/// **A refused key write names the bots that may make it** (rule 261), and when nobody may, the
/// way on. It sends for no "whoever" and never for the operator, who acts through the assistant.
#[test]
fn a_refused_key_write_names_who_may_and_nobody_unnamed() {
    let said = |may, allowed: &[&str]| {
        let allowed: Vec<_> = allowed.iter().map(ToString::to_string).collect();
        key_not_yours(&handle("bot:sigma"), "a_key", may, &allowed).to_string()
    };
    let rows = [
        (
            MayWrite::Superior,
            &["bot:gamma", "bot:omega"][..],
            &["bot:gamma", "bot:omega"][..],
        ),
        (MayWrite::Ancestor, &["bot:gamma"], &["bot:gamma"]),
        (
            MayWrite::Superior,
            &[],
            &["the handle of the bot it reports to"],
        ),
        (MayWrite::Subject, &[], &["only 'bot:sigma' itself"]),
        (MayWrite::DifferentIdentity, &[], &["different identity"]),
        (MayWrite::WritersSuperior, &[], &["under a manager"]),
        (MayWrite::RequestSpec, &[], &["target_bot", "recorded"]),
        (MayWrite::RequestSpec, &["bot:marge"], &["bot:marge"]),
        (MayWrite::RequestStatus, &[], &["bound_app", "grant"]),
        (MayWrite::RequestGeneration, &[], &["spec"]),
    ];
    for (may, allowed, words) in rows {
        let said = said(may, allowed);
        for word in words.iter().chain(&["a_key", "bot:sigma"]) {
            assert!(said.contains(word), "{may:?} {word}: {said}");
        }
        for word in ["whoever", "  ", "\n"] {
            assert!(!said.contains(word), "{may:?} says {word:?}: {said}");
        }
        let to_a_person = matches!(may, MayWrite::DifferentIdentity);
        assert_eq!(said.contains("operator"), to_a_person, "{may:?}: {said}");
    }
}

/// **A ceiling on thoughts is there on purpose, and its refusal says when to ask for a change.**
/// `rule_seats` has the same guard and is told no such thing.
#[test]
fn only_a_ceiling_on_thoughts_is_told_when_it_may_change() {
    let gamma = handle("bot:gamma");
    let told = |key: &str| {
        let refused = key_not_yours(&gamma, key, MayWrite::DifferentIdentity, &[]);
        refused.to_string().contains("the job of 'bot:gamma'")
    };
    for key in [THOUGHT_CAPACITY, THOUGHT_BODY_CAP, THOUGHT_AGES_AFTER_RUNS] {
        assert!(told(key), "{key}");
    }
    assert!(!told("rule_seats"));
}

/// **A refused merge sends for a bot only when one may make it**, and offers to archive the claim
/// only when that opens the way. A request is told to stay where it is.
#[test]
fn a_refused_merge_offers_only_what_opens() {
    let above = |bots: &[&str]| Lineage {
        above: bots.iter().map(|bot| handle(bot)).collect(),
        holds: ["reports_to", "target_bot"].map(String::from).into(),
        ..Lineage::default()
    };
    let said = |duplicate: &str, survivor: &str, key: &str, lineage: &Lineage, own: &Lineage| {
        let carried = BTreeMap::from([(key.to_string(), "x".to_string())]);
        let (duplicate, survivor) = (handle(duplicate), handle(survivor));
        let caller = handle("bot:lisa");
        let refused = refuses_merge_carrying(
            &caller,
            &survivor,
            &duplicate,
            &carried,
            Some(lineage),
            Some(own),
        );
        refused.expect("lisa may not").to_string()
    };
    let (otto, nobody, lisa) = (above(&["bot:otto"]), above(&[]), above(&["bot:lisa"]));
    let (scrapbook, theta) = ("topic:scrapbook", "bot-request:theta");
    let named = said(scrapbook, theta, "desired", &otto, &lisa);
    assert!(
        named.contains("bot:otto") && named.contains("Ask one who may"),
        "{named}"
    );
    let unnamed = said(scrapbook, theta, "desired", &nobody, &lisa);
    assert!(!unnamed.contains("Ask one who may"), "{unnamed}");
    let request = said(theta, scrapbook, "desired", &otto, &otto);
    assert!(
        request.contains("Leave 'bot-request:theta' where it is"),
        "{request}"
    );
    for said in [&named, &unnamed, &request] {
        assert!(!said.contains("  ") && !said.contains("ceiling"), "{said}");
    }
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
    let refused = refuses_thought_over_cap(&handle("bot:gamma"), "abcdef", None, Some(5), None);
    let said = refused.expect("over the cap").to_string();
    for word in ["onto the thing it points at", "archive", CAP_IS_DELIBERATE] {
        assert!(said.contains(word), "{word}: {said}");
    }
}

/// **A full room says its size is deliberate and names the moves that work in it.** A room of
/// size nought has nothing to give up, so it is told that its capacity has to move first.
#[test]
fn a_full_room_names_the_moves_that_work_in_it() {
    let said = |live: usize, capacity, edit| {
        let gamma = handle("bot:gamma");
        let thought = build_fact(
            FactId("f1".into()),
            gamma.clone(),
            "a thought",
            jiff::civil::date(2026, 4, 10),
        );
        let refused = room_is_full(&gamma, vec![thought; live], capacity, 0, edit);
        MemoryError::from(refused).to_string()
    };
    //   (live, capacity, an edit, what it says, what it does not)
    let rows = [
        (
            3,
            3,
            false,
            &["deliberate", "drop", "borrow", "go unwritten"][..],
            &["Archive"][..],
        ),
        (
            4,
            3,
            false,
            &["deliberate", "Archive 2"],
            &["borrow", "naming drop"],
        ),
        (
            3,
            3,
            true,
            &["deliberate", "Archive 1", "through capture"],
            &["naming drop"],
        ),
        (
            0,
            0,
            false,
            &["thought_capacity above 0"],
            &["deliberate", "naming drop"],
        ),
    ];
    for (live, capacity, edit, says, never) in rows {
        let said = said(live, capacity, edit);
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
