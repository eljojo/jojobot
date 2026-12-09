//! **The bags a claim holds after each edit that changes one.** A write answers
//! with the claim the State holds, so `sets` may never name a key that `fields`
//! does not hold.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{apply, record, shipped_state};
use super::super::{ClaimEvent, State};
use super::tests::{request as capture_of, thing};
use super::{CaptureRequest, PatchRequest, prepare, prepare_patch};
use crate::memory::{FactPatch, Provenance, Standing};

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
