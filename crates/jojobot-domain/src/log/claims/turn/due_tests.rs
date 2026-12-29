//! Which writes move the day a thing falls due: each act that writes a key it is worked out from,
//! once, on the claim that writes it.

use super::*;
use crate::log::claims::tests::{Thing, state_of};
use crate::log::claims::tried;
use crate::memory::Provenance;
use crate::testing::*;

const ALPHA: &str = "thing:alpha";

/// `act` in a change over `handle`, whose stored day is not the day its `runs_out` sets.
fn over_a_stale_day(handle: &str, act: impl FnOnce(&mut Turn<'_>, &EntityId)) {
    let state = state_of(&[Thing {
        handle,
        sets: &[("runs_out", "2026-06-01"), (DUE_ON, "2026-05-01")],
        ..Thing::default()
    }]);
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    tried(&state, Actor::Operator, at, |turn| {
        act(turn, &EntityId(handle.into()));
        Ok(())
    })
    .expect("the turn is whole");
}

fn says(keys: &[(&str, &str)]) -> FactPatch {
    let keys: Fields = keys
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let day = jiff::civil::date(2026, 4, 19);
    build_new_fact(EntityId(ALPHA.into()), "a claim", day)
        .with_fields(keys)
        .said()
}

fn sets(keys: &[(&str, &str)]) -> FactPatch {
    let mut said = says(keys);
    said.sets = said.fields.keys().cloned().collect();
    said
}

/// The days `act` writes, each with the claim it is on.
fn days(
    turn: &mut Turn<'_>,
    act: impl FnOnce(&mut Turn<'_>) -> Result<RecordId, MemoryError>,
) -> (RecordId, Vec<(RecordId, String)>) {
    let from = turn.change.events.len();
    let done = act(turn).expect("it lands");
    let made = turn.change.events[from..].iter();
    let made = made.filter_map(|event| match &event.payload {
        ClaimEvent::FieldWritten {
            record,
            key,
            write: FieldValue::Set(day),
            ..
        } if key.0 == DUE_ON => Some((record.clone(), day.clone())),
        _ => None,
    });
    (done, made.collect())
}

/// **One act moves the day once**, on the claim that writes its key, whichever act it is. A turn of
/// a loop is one act of two claims, and the day is on the one that holds the schedule.
#[test]
fn each_kind_of_act_moves_the_day_once() {
    over_a_stale_day(ALPHA, |turn, thing| {
        let first = sets(&[("runs_out", "2026-07-01")]);
        let (made, moved) = days(turn, |turn| turn.new_claim(Voice::First, thing, first));
        assert_eq!(moved, [(made, "2026-07-01".to_string())], "a first claim");

        let said = sets(&[("runs_out", "2026-07-02")]);
        let (made, moved) = days(turn, |turn| turn.capture(thing, said));
        assert_eq!(moved, [(made.clone(), "2026-07-02".to_string())]);

        let at = turn.fact(&made).expect("the claim").address();
        let edit = build_fact_patch()
            .with_fields([("runs_out".to_string(), "2026-07-03".to_string())].into())
            .with_sets(["runs_out".to_string()].into());
        let (made, moved) = days(turn, |turn| turn.edit(&at, edit));
        assert_eq!(moved, [(made, "2026-07-03".to_string())], "an edit");

        let ran = sets(&[("runs_out", "2026-07-04")]);
        let schedule = sets(&[("runs_out", "2026-07-05")]);
        let (said, moved) = days(turn, |turn| turn.check_in(thing, ran, |_| schedule));
        assert_eq!(moved.len(), 1, "a check-in: {moved:?}");
        assert_eq!(moved[0].1, "2026-07-05");
        assert_ne!(moved[0].0, said, "what was said keeps who backs it");
    });
}

/// **A label of a claim is no key of the thing**, so a claim that carries one leaves the day where
/// it is, a stale one too, and stays the word of who said it.
#[test]
fn a_label_that_stays_on_its_claim_moves_no_day() {
    for label in [("status", "now"), ("runs_out", "2026-09-01")] {
        over_a_stale_day(ALPHA, |turn, thing| {
            let said = |turn: &mut Turn<'_>, inferred| {
                let backed = match inferred {
                    true => Provenance::Inference,
                    false => Provenance::Testimony,
                };
                turn.capture(thing, says(&[label]).with_provenance(Some(backed)))
            };
            let (made, moved) = days(turn, |turn| Ok(turn.sourced(said)?.0));
            assert_eq!(moved, [], "{label:?}");
            let backed = turn.fact(&made).expect("the claim").provenance;
            assert_eq!(backed, Provenance::Testimony, "{label:?}");
        });
    }
}

/// **A status finishes a thing of a kind with columns alone**, so it moves the day of no other.
#[test]
fn a_status_moves_the_day_of_a_kind_with_columns_alone() {
    for (handle, moves) in [(ALPHA, false), ("work:alpha", true)] {
        over_a_stale_day(handle, |turn, thing| {
            let said = sets(&[("status", "now")]);
            let (_, moved) = days(turn, |turn| turn.capture(thing, said));
            assert_eq!(!moved.is_empty(), moves, "{handle}: {moved:?}");
        });
    }
}
