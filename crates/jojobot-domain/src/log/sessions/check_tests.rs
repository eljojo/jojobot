use super::tests::{at, hash, ready, started};
use super::*;
use crate::log::{ObjectId, RunId};
use crate::session::{EntryId, RetiredBy};

fn run() -> RunId {
    RunId("abc123".into())
}

fn entry(name: &str, ordinal: u64) -> SessionEvent {
    SessionEvent::JournalEntryWritten {
        run: run(),
        entry: EntryId(name.into()),
        ordinal,
        at: at(1),
        on: None,
        text: "words".into(),
        beat: None,
        closing: false,
        closing_focus: None,
    }
}

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 9, 1)
}

fn served(chars: u64) -> SessionEvent {
    SessionEvent::ServedCounted {
        run: run(),
        day: day(),
        chars,
    }
}

fn issued(letter: char) -> SessionEvent {
    SessionEvent::SessionKeyIssued {
        run: run(),
        bot: ObjectId("alpha".into()),
        verifier: hash(letter),
        minted_at: at(0),
    }
}

/// **A batch is admitted exactly when applying it would succeed**, whatever the batch does to
/// itself on the way: the same answer from the check and from the interpreter.
#[test]
fn a_batch_is_admitted_when_and_only_when_it_applies() {
    let (mut state, mut log) = ready();
    let begun = prepare_start(&state, started()).unwrap();
    for event in begun.events {
        state.apply(&event).unwrap();
        log.push(event);
    }
    let cases: Vec<(&str, Vec<SessionEvent>)> = vec![
        ("a first entry", vec![entry("e1", 1)]),
        ("two entries in order", vec![entry("e1", 1), entry("e2", 2)]),
        ("one ordinal twice", vec![entry("e1", 1), entry("e2", 1)]),
        ("one entry twice", vec![entry("e1", 1), entry("e1", 2)]),
        ("an ordinal skipped", vec![entry("e1", 2)]),
        ("a key", vec![issued('a')]),
        ("one verifier twice", vec![issued('a'), issued('a')]),
        (
            "a key replaced",
            vec![
                issued('a'),
                SessionEvent::SessionKeyRetired {
                    run: run(),
                    verifier: hash('a'),
                    by: RetiredBy::Resumed,
                    at: at(2),
                    replaced_by: Some(hash('b')),
                },
            ],
        ),
        ("a day's count", vec![served(5)]),
        ("a count over the range", vec![served(u64::MAX), served(1)]),
        (
            "a reset beyond the total",
            vec![
                served(5),
                SessionEvent::ServedReset {
                    run: run(),
                    previous_total: 6,
                    at: at(3),
                },
            ],
        ),
        (
            "an imported run after the import completed",
            vec![SessionEvent::SessionImported(Box::new(Imported {
                started: started(),
                stored_sid: None,
                state: crate::session::SessionState::Active,
                agent: None,
                stated_day: None,
                window: Window::Closed,
                charter_told: None,
                displaced_by: None,
                key: None,
                entries: Vec::new(),
                history: Vec::new(),
                unreadable: Vec::new(),
                served_total: 0,
                served_days: Vec::new(),
            }))],
        ),
        (
            "an unknown run",
            vec![SessionEvent::ServedCounted {
                run: RunId("zzz999".into()),
                day: day(),
                chars: 1,
            }],
        ),
    ];
    for (name, events) in cases {
        let mut applied = state.clone();
        let applies = events.iter().try_for_each(|event| applied.apply(event));
        assert_eq!(
            state.check(events.iter()).is_ok(),
            applies.is_ok(),
            "{name}: check says {:?}, apply says {applies:?}",
            state.check(events.iter())
        );
    }
}
