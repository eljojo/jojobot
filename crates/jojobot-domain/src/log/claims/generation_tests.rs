//! The generation a batch makes on a bot request: one past the highest ever
//! written, only when the folded spec differs after the batch.

use super::generation::Generation;
use super::tests::{apply, archived, body, claim, created, object, record, replay, write};
use super::{ClaimEvent, State};

/// A request and a plain thing, each with its handle.
fn world() -> Vec<ClaimEvent> {
    crate::memory::kinds::load_shipped();
    let mut events = Vec::new();
    for (id, kind, handle) in [
        ("k1", "bot-request", "bot-request:alpha"),
        ("k2", "bot-request", "bot-request:beta"),
        ("k3", "thing", "thing:gamma"),
    ] {
        events.push(ClaimEvent::ObjectCreated {
            object: object(id),
            body: body(kind, handle),
        });
        events.push(ClaimEvent::AddressBound {
            object: object(id),
            address: handle.into(),
        });
    }
    events
}

/// A request that holds `desired` under generation `number`, written by the
/// claim `label` of record `id`.
fn holding(id: &str, label: &str, home: &str, desired: &str, number: &str) -> Vec<ClaimEvent> {
    vec![
        created(id, claim(label, home, "a spec", 1)),
        write(id, home, "desired", 1, desired),
        write(id, home, "generation", 1, number),
    ]
}

fn generations(state: &State, pending: &[ClaimEvent]) -> Vec<Generation> {
    state.generations_after(pending, &[])
}

fn made(object_id: &str, record_id: &str, number: u64) -> Generation {
    Generation {
        object: object(object_id),
        handle: crate::memory::EntityId(
            match object_id {
                "k1" => "bot-request:alpha",
                _ => "bot-request:beta",
            }
            .into(),
        ),
        record: record(record_id),
        live: true,
        number,
    }
}

#[test]
fn the_first_spec_written_makes_generation_one() {
    let state = replay(&world());
    let pending = [
        created("r1", claim("f1", "k1", "a spec", 1)),
        write("r1", "k1", "desired", 1, "running"),
    ];
    assert_eq!(generations(&state, &pending), vec![made("k1", "r1", 1)]);
}

/// **A request made in the batch that sets its spec is known by the handle the
/// batch binds**, and not by the display name it is created under.
#[test]
fn a_request_made_in_the_same_batch_is_known_by_its_handle() {
    let state = replay(&world());
    let pending = [
        ClaimEvent::ObjectCreated {
            object: object("k5"),
            body: body("bot-request", "Gamma, a request"),
        },
        ClaimEvent::AddressBound {
            object: object("k5"),
            address: "bot-request:gamma".into(),
        },
        created("r1", claim("f1", "k5", "a spec", 1)),
        write("r1", "k5", "desired", 1, "running"),
    ];
    let numbers = generations(&state, &pending);
    assert_eq!(numbers.len(), 1);
    assert_eq!(numbers[0].handle.0, "bot-request:gamma");
    assert!(numbers[0].live);
}

#[test]
fn a_resend_of_the_spec_makes_none() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    let state = replay(&events);
    let pending = [
        created("r2", claim("f2", "k1", "again", 2)),
        write("r2", "k1", "desired", 2, "running"),
    ];
    assert_eq!(generations(&state, &pending), Vec::new());
}

#[test]
fn a_changed_spec_makes_one_past_the_highest_ever() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    events.extend([
        created("r2", claim("f2", "k1", "stop", 2)),
        write("r2", "k1", "desired", 2, "stopped"),
        write("r2", "k1", "generation", 2, "2"),
        // A number once issued names a spec for good, whatever became of its claim.
        archived("r2", "f2", "k1"),
    ]);
    let state = replay(&events);
    let pending = [
        created("r3", claim("f3", "k1", "run", 3)),
        write("r3", "k1", "desired", 3, "stopped"),
    ];
    assert_eq!(generations(&state, &pending), vec![made("k1", "r3", 3)]);
}

#[test]
fn a_batch_that_touches_two_requests_makes_one_for_each() {
    let state = replay(&world());
    let pending = [
        created("r1", claim("f1", "k1", "a spec", 1)),
        write("r1", "k1", "desired", 1, "running"),
        created("r2", claim("f1", "k2", "a spec", 1)),
        write("r2", "k2", "desired", 1, "running"),
        write("r1", "k1", "model", 1, "alpha-model"),
    ];
    assert_eq!(
        generations(&state, &pending),
        vec![made("k1", "r1", 1), made("k2", "r2", 1)]
    );
}

#[test]
fn a_batch_that_carries_its_own_generation_is_not_numbered_again() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    let state = replay(&events);
    let pending = [
        created("r2", claim("f2", "k1", "stop", 2)),
        write("r2", "k1", "desired", 2, "stopped"),
        write("r2", "k1", "generation", 2, "2"),
    ];
    assert_eq!(generations(&state, &pending), Vec::new());
}

#[test]
fn a_batch_that_touches_no_spec_key_makes_none() {
    let state = replay(&world());
    let pending = [
        created("r1", claim("f1", "k1", "a note", 1)),
        write("r1", "k1", "remark", 1, "hello"),
    ];
    assert_eq!(generations(&state, &pending), Vec::new());
}

#[test]
fn a_thing_that_is_no_request_makes_none() {
    let state = replay(&world());
    let pending = [
        created("r1", claim("f1", "k3", "a spec", 1)),
        write("r1", "k3", "desired", 1, "running"),
    ];
    assert_eq!(generations(&state, &pending), Vec::new());
}

#[test]
fn taking_back_the_claim_that_holds_the_spec_makes_the_next_number() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    let state = replay(&events);
    let pending = [archived("r1", "f1", "k1")];
    let withdrawn = Generation {
        live: false,
        ..made("k1", "r1", 2)
    };
    assert_eq!(generations(&state, &pending), vec![withdrawn]);
}

/// **The claim written beside a taken-back one is dated the day it is given.**
/// The day comes from the caller, so a run whose day is not the UTC day of the
/// write dates it like the run's other writes.
#[test]
fn the_claim_beside_a_taken_back_one_takes_the_day_it_is_given() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    let state = replay(&events);
    let pending = [archived("r1", "f1", "k1")];
    let given = jiff::civil::date(2026, 11, 7);
    let written = state.generation_events(&pending, &[], given, || record("r2"));
    let dated: Vec<_> = written
        .iter()
        .filter_map(|event| match event {
            ClaimEvent::RecordCreated { claim, .. } => Some(claim.recorded_at),
            _ => None,
        })
        .collect();
    assert_eq!(dated, vec![given], "{written:?}");
}

#[test]
fn a_batch_not_applied_changes_nothing_in_the_state() {
    let mut events = world();
    events.extend(holding("r1", "f1", "k1", "running", "1"));
    let mut state = replay(&events);
    let before = state.clone();
    let pending = [archived("r1", "f1", "k1")];
    let _ = generations(&state, &pending);
    assert_eq!(
        state, before,
        "the question reads the State and writes nothing"
    );
    for event in &pending {
        apply(&mut state, event);
    }
    assert_ne!(state, before);
}

/// **A merge is a batch that touches the survivor's spec**: the folded request's
/// writes join the survivor's stream in the places the event names, and the number
/// is one past the highest ever written on either side.
mod merging {
    use super::*;
    use crate::log::claims::{KeyId, MovedRecord, MovedWrite};

    /// `k1` holds `survivor_spec` under generation 1; `k2` holds `folded_spec`
    /// under generation 1.
    fn two_requests(survivor_spec: &str, folded_spec: &str) -> State {
        let mut events = world();
        events.extend(holding("r1", "f1", "k1", survivor_spec, "1"));
        events.extend(holding("r2", "f1", "k2", folded_spec, "1"));
        replay(&events)
    }

    /// The merge of `k2` into `k1`, with the folded claim given the label `f2` and
    /// the folded writes placed after the survivor's, as a newer write is.
    fn folding_k2_into_k1() -> Vec<ClaimEvent> {
        let moved = |key: &str| MovedWrite {
            record: record("r2"),
            key: KeyId(key.into()),
            from_ordinal: 1,
            ordinal: 2,
        };
        vec![
            created("r9", claim("f3", "k1", "merged", 3)),
            ClaimEvent::ObjectsMerged {
                folded: object("k2"),
                survivor: object("k1"),
                records: vec![MovedRecord {
                    record: record("r2"),
                    label: "f2".into(),
                }],
                writes: vec![moved("desired"), moved("generation")],
            },
        ]
    }

    #[test]
    fn a_merge_that_changes_the_survivors_spec_makes_the_next_number() {
        let state = two_requests("running", "stopped");
        assert_eq!(
            generations(&state, &folding_k2_into_k1()),
            vec![made("k1", "r9", 2)]
        );
    }

    #[test]
    fn a_merge_that_leaves_the_spec_as_it_was_makes_none() {
        let state = two_requests("running", "running");
        assert_eq!(generations(&state, &folding_k2_into_k1()), Vec::new());
    }

    /// **The places the event names decide which write is newest.** A folded write
    /// placed before the survivor's own leaves the survivor's spec as it was.
    #[test]
    fn a_folded_write_placed_before_the_survivors_leaves_the_spec_as_it_was() {
        let state = two_requests("running", "stopped");
        let placed = |record_id: &str, key: &str, from: u64, to: u64| MovedWrite {
            record: record(record_id),
            key: KeyId(key.into()),
            from_ordinal: from,
            ordinal: to,
        };
        let pending = [
            created("r9", claim("f3", "k1", "merged", 3)),
            ClaimEvent::ObjectsMerged {
                folded: object("k2"),
                survivor: object("k1"),
                records: vec![MovedRecord {
                    record: record("r2"),
                    label: "f2".into(),
                }],
                writes: vec![
                    placed("r2", "desired", 1, 1),
                    placed("r1", "desired", 1, 2),
                    placed("r2", "generation", 1, 1),
                    placed("r1", "generation", 1, 2),
                ],
            },
        ];
        assert_eq!(generations(&state, &pending), Vec::new());
    }

    #[test]
    fn a_merge_of_things_that_are_no_requests_makes_none() {
        let mut events = world();
        events.extend(holding("r1", "f1", "k1", "running", "1"));
        events.push(created("r4", claim("f1", "k3", "a thing", 1)));
        let state = replay(&events);
        let pending = [ClaimEvent::ObjectsMerged {
            folded: object("k1"),
            survivor: object("k3"),
            records: Vec::new(),
            writes: Vec::new(),
        }];
        assert_eq!(generations(&state, &pending), Vec::new());
    }

    /// **The number is the one a replay of the batch would read**: the state that
    /// applies the merge and the generation it was given folds to the new spec.
    #[test]
    fn the_number_a_merge_makes_names_the_spec_the_merged_state_folds_to() {
        let mut state = two_requests("running", "stopped");
        let merge = folding_k2_into_k1();
        let numbers =
            state.generation_events(&merge, &[], jiff::civil::date(2026, 4, 4), || record("r10"));
        for event in merge.iter().chain(&numbers) {
            apply(&mut state, event);
        }
        assert_eq!(
            state.next_ordinal(&object("k1"), &KeyId("generation".into())),
            4,
            "the number takes the place after the two streams the merge joined"
        );
        let fields = state.fields(&object("k1"), &[]);
        assert_eq!(fields.get("generation").map(String::as_str), Some("2"));
        assert_eq!(fields.get("desired").map(String::as_str), Some("stopped"));
    }
}
