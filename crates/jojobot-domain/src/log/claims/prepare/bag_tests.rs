//! **The bags a claim holds after each edit that changes one.** A write answers
//! with the claim the State holds, so `sets` may never name a key that `fields`
//! does not hold.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{apply, object, record, shipped_state};
use super::super::{ClaimEvent, State};
use super::tests::{request as capture_of, thing};
use super::{CaptureRequest, PatchRequest, Refusal, prepare, prepare_patch};
use crate::memory::types::{DeclaredType, Field};
use crate::memory::{FactPatch, MemoryError, Provenance, Standing};

fn pairs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn named(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| key.to_string()).collect()
}

fn applied(state: &mut State, events: Vec<ClaimEvent>) {
    for event in &events {
        apply(state, event);
    }
}

#[test]
fn a_claim_names_as_settings_only_the_keys_it_still_holds() {
    let mut state = shipped_state();
    for event in thing("thing:alpha") {
        apply(&mut state, &event);
    }
    // An inference, so no edit meets the rule for testimony.
    let mut first = CaptureRequest {
        fields: pairs(&[("own_key", "o"), ("set_key", "s")]),
        sets: named(&["set_key"]),
        ..capture_of("thing:alpha")
    };
    first.draft.provenance = Provenance::Inference;
    first.draft.standing = Standing::Open;
    let events = prepare(&state, &[], &first).expect("the claim lands");
    applied(&mut state, events);
    let claim = state.fact(&record("new")).expect("the claim reads");

    // Each edit: the fields sent, those sent as settings, those cleared, and the
    // fields and settings the claim holds afterwards.
    for (sent, sets, clear, fields_after, sets_after) in [
        (
            vec![],
            vec![],
            vec!["set_key"],
            vec![("own_key", "o")],
            vec![],
        ),
        (
            vec![("set_key", "t")],
            vec!["set_key"],
            vec![],
            vec![("own_key", "o"), ("set_key", "t")],
            vec!["set_key"],
        ),
        (
            vec![("own_key", "p")],
            vec!["own_key"],
            vec![],
            vec![("own_key", "p"), ("set_key", "t")],
            vec!["own_key", "set_key"],
        ),
        (
            vec![("third", "x")],
            vec!["third"],
            vec!["own_key"],
            vec![("set_key", "t"), ("third", "x")],
            vec!["set_key", "third"],
        ),
    ] {
        let asked = PatchRequest {
            address: claim.address().to_string(),
            patch: FactPatch {
                fields: pairs(&sent),
                sets: named(&sets),
                clear_fields: clear.iter().map(|key| key.to_string()).collect(),
                ..FactPatch::default()
            },
            door: capture_of("thing:alpha").door,
            today: jiff::civil::date(2026, 11, 18),
            retraction: false,
        };
        let events = prepare_patch(&state, &[], &asked).expect("the edit lands");
        applied(&mut state, events);
        let held = state.fact(&record("new")).expect("the claim reads");
        assert_eq!(
            (held.fields, held.sets),
            (pairs(&fields_after), named(&sets_after)),
            "{sent:?} {sets:?} {clear:?}"
        );
    }
}

/// **A key stays in the bag it was first written under, and only a setting
/// reaches the thing.** A new own field stays on the claim. A setting named as an
/// own field is refused by name; an own field named as a setting moves in the one
/// call and reaches the thing from that write on. A clear takes a setting off the
/// thing, and the same key written afterwards as an own field stays on the claim.
/// A key that only describes a claim is no setting.
#[test]
fn a_key_stays_in_its_bag_and_only_a_setting_reaches_the_thing() {
    let declared = vec![DeclaredType::shipped(
        "bags-label",
        vec![Field::describing("label")],
    )];
    let mut state = shipped_state();
    for event in thing("thing:alpha") {
        apply(&mut state, &event);
    }
    let mut first = CaptureRequest {
        fields: pairs(&[("own_key", "o"), ("set_key", "s")]),
        sets: named(&["set_key"]),
        ..capture_of("thing:alpha")
    };
    first.draft.provenance = Provenance::Inference;
    first.draft.standing = Standing::Open;
    let events = prepare(&state, &declared, &first).expect("the claim lands");
    applied(&mut state, events);
    let written = state.fact(&record("new")).expect("the claim reads");
    assert_eq!(
        (written.fields.clone(), written.sets.clone()),
        (
            pairs(&[("own_key", "o"), ("set_key", "s")]),
            named(&["set_key"])
        ),
        "the claim carries both bags and sets only one"
    );
    let address = written.address().to_string();
    let thing_fields = |state: &State| state.fields(&object("thing:alpha"), &declared);
    let edit = |state: &State, fields: &[(&str, &str)], sets: &[&str], clear: &[&str]| {
        let asked = PatchRequest {
            address: address.clone(),
            patch: FactPatch {
                fields: pairs(fields),
                sets: named(sets),
                clear_fields: clear.iter().map(|key| key.to_string()).collect(),
                ..FactPatch::default()
            },
            door: capture_of("thing:alpha").door,
            today: jiff::civil::date(2026, 11, 18),
            retraction: false,
        };
        prepare_patch(state, &declared, &asked)
    };
    let refused_in_other_bag = |outcome: Result<Vec<ClaimEvent>, Refusal>, key: &str| {
        assert!(
            matches!(&outcome, Err(Refusal::Invalid(MemoryError::KeyInOtherBag { key: named, .. }))
                if named == key),
            "{key} is refused by name: {outcome:?}"
        );
    };

    let held = thing_fields(&state);
    assert_eq!(held.get("set_key").map(String::as_str), Some("s"));
    assert!(
        !held.contains_key("own_key"),
        "an own field stays on the claim"
    );

    refused_in_other_bag(edit(&state, &[("set_key", "t")], &[], &[]), "set_key");
    let moved = edit(&state, &[("own_key", "p")], &["own_key"], &[]).expect("the move lands");
    applied(&mut state, moved);
    assert_eq!(
        thing_fields(&state).get("own_key").map(String::as_str),
        Some("p")
    );

    let both = edit(
        &state,
        &[("own_key", "o2"), ("set_key", "s2")],
        &["own_key", "set_key"],
        &[],
    )
    .expect("each key stays in its bag");
    applied(&mut state, both);
    assert_eq!(
        thing_fields(&state).get("set_key").map(String::as_str),
        Some("s2")
    );
    assert_eq!(
        state.key_history(&object("thing:alpha"), "set_key").len(),
        2,
        "every write that reaches the thing is in the history of its key"
    );

    refused_in_other_bag(edit(&state, &[("own_key", "back")], &[], &[]), "own_key");
    let cleared = edit(&state, &[], &[], &["set_key"]).expect("a clear takes a setting off");
    applied(&mut state, cleared);
    assert!(!thing_fields(&state).contains_key("set_key"));
    let own = edit(&state, &[("set_key", "own")], &[], &[]).expect("now an own field");
    applied(&mut state, own);
    assert!(!thing_fields(&state).contains_key("set_key"));
    assert_eq!(
        state.fact(&record("new")).expect("the claim reads").fields["set_key"],
        "own"
    );

    let labelled = edit(&state, &[("label", "x")], &["label"], &[]);
    assert!(
        matches!(&labelled, Err(Refusal::Invalid(MemoryError::InvalidFact(said))) if said.contains("label")),
        "{labelled:?}"
    );
    assert!(edit(&state, &[("label", "x")], &[], &[]).is_ok());
}

/// **A deadline on a claim about a thing does not make the thing owed.** A key
/// written as an own field stays on its claim, so the fold the owed read is
/// handed does not hold it. The same key in a bare map is owed after its day,
/// which says the read understands the key and the negative is no accident.
#[test]
fn a_deadline_written_as_an_own_field_does_not_make_the_thing_owed() {
    use crate::attention::{RUNS_OUT, owed, shipped};

    let mut state = shipped_state();
    for event in thing("thing:alpha") {
        apply(&mut state, &event);
    }
    let mut sent = CaptureRequest {
        fields: pairs(&[(RUNS_OUT, "2026-06-01")]),
        ..capture_of("thing:alpha")
    };
    sent.draft.provenance = Provenance::Inference;
    sent.draft.standing = Standing::Open;
    let events = prepare(&state, &[], &sent).expect("the claim lands");
    applied(&mut state, events);

    let after = jiff::civil::date(2026, 6, 2);
    let carriers = shipped();
    let carriers: Vec<&dyn crate::attention::Carrier> =
        carriers.iter().map(|carrier| carrier.as_ref()).collect();
    assert_eq!(
        state.fact(&record("new")).expect("the claim reads").fields[RUNS_OUT],
        "2026-06-01",
        "the claim keeps the deadline it was written with"
    );
    assert!(
        owed(&carriers, &pairs(&[(RUNS_OUT, "2026-06-01")])).owed_on(after),
        "the owed read understands the key, so the answer below means something"
    );
    // The fold a read serves: the held fold under the State's own declarations.
    let declared = state.declared_types_shared();
    let folded = state.fields_served(&object("thing:alpha"), &declared);
    assert!(
        !owed(&carriers, &folded).owed_on(after),
        "a thing is owed because one claim about it carries a deadline: {folded:?}"
    );
}
