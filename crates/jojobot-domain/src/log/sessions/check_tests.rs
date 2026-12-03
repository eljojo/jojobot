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

fn imported(run: &str, card: &str) -> SessionEvent {
    let mut begun = started();
    begun.run = RunId(run.into());
    begun.card = crate::log::SessionCardId(card.into());
    SessionEvent::SessionImported(Box::new(Imported {
        started: begun,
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
    }))
}

fn keyed(run: &str, card: &str, letter: char) -> SessionEvent {
    let SessionEvent::SessionImported(mut image) = imported(run, card) else {
        unreachable!()
    };
    image.key = Some(ImportedKey {
        verifier: Some(hash(letter)),
        retired: None,
        taken_at: None,
    });
    SessionEvent::SessionImported(image)
}

fn with_history(run: &str, card: &str, ordinals: &[u64]) -> SessionEvent {
    let SessionEvent::SessionImported(mut image) = imported(run, card) else {
        unreachable!()
    };
    image.history = ordinals
        .iter()
        .map(|ordinal| ImportedHistory {
            ordinal: *ordinal,
            kind: Some("focus".into()),
            value: Some("working".into()),
            at: Some(at(1)),
        })
        .collect();
    SessionEvent::SessionImported(image)
}

fn with_entry(run: &str, card: &str, wordings: &[u64]) -> SessionEvent {
    let SessionEvent::SessionImported(mut image) = imported(run, card) else {
        unreachable!()
    };
    image.entries = vec![ImportedEntry {
        ordinal: 1,
        entry: crate::session::JournalEntry {
            id: EntryId("e1".into()),
            at: at(1),
            on: None,
            text: "words".into(),
            touched: None,
            beat: None,
            closing_focus: None,
            closing: false,
        },
        wordings: wordings
            .iter()
            .map(|ordinal| ImportedWording {
                ordinal: *ordinal,
                text: "words".into(),
                touched: None,
                at: at(1),
            })
            .collect(),
    }];
    SessionEvent::SessionImported(image)
}

fn written(run: &str, name: &str, ordinal: u64) -> SessionEvent {
    SessionEvent::JournalEntryWritten {
        run: RunId(run.into()),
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

fn revised(run: &str, wording_ordinal: u64) -> SessionEvent {
    SessionEvent::JournalEntryRevised {
        run: RunId(run.into()),
        entry: EntryId("e1".into()),
        wording_ordinal,
        text: "other words".into(),
        touched: None,
        at: at(2),
    }
}

fn usage(verb: &str, outcome: &str) -> SessionEvent {
    SessionEvent::RunUsageImported(ImportedRunUsage {
        run: RunId("abc123".into()),
        verb: verb.into(),
        outcome: outcome.into(),
        fix_by: None,
        code: None,
        calls: 1,
    })
}

fn charter(source: &str) -> SessionEvent {
    SessionEvent::CharterImported(ImportedCharter {
        source: source.into(),
        bot: ObjectId("alpha".into()),
        current: None,
        history: Vec::new(),
    })
}

/// **An import batch is admitted exactly when applying it would succeed**: the boot writes
/// these before the import completes, and a batch that admission lets through and apply
/// refuses would leave the State half applied.
#[test]
fn an_import_batch_is_admitted_when_and_only_when_it_applies() {
    let state = State::default();
    let completed = SessionEvent::SessionsImportCompleted;
    let cases: Vec<(&str, Vec<SessionEvent>)> = vec![
        ("one imported run", vec![imported("abc123", "alpha")]),
        (
            "two runs on one card",
            vec![imported("abc123", "alpha"), imported("def456", "alpha")],
        ),
        (
            "a run after the import completed in the batch",
            vec![completed.clone(), imported("abc123", "alpha")],
        ),
        (
            "two runs on one verifier",
            vec![keyed("abc123", "alpha", 'a'), keyed("def456", "beta", 'a')],
        ),
        (
            "a history whose ordinals go back",
            vec![with_history("abc123", "alpha", &[2, 1])],
        ),
        (
            "a run's usage",
            vec![imported("abc123", "alpha"), usage("recall", "landed")],
        ),
        (
            "a usage with an outcome no call makes",
            vec![imported("abc123", "alpha"), usage("recall", "lost")],
        ),
        (
            "one usage twice",
            vec![
                imported("abc123", "alpha"),
                usage("recall", "landed"),
                usage("recall", "landed"),
            ],
        ),
        (
            "a usage after the import completed",
            vec![
                imported("abc123", "alpha"),
                completed.clone(),
                usage("recall", "landed"),
            ],
        ),
        (
            "an entry after an imported entry of the same ordinal",
            vec![
                with_entry("abc123", "alpha", &[1]),
                written("abc123", "e2", 1),
            ],
        ),
        (
            "an entry after an imported entry",
            vec![
                with_entry("abc123", "alpha", &[1]),
                written("abc123", "e2", 2),
            ],
        ),
        (
            "an imported entry written again",
            vec![
                with_entry("abc123", "alpha", &[1]),
                written("abc123", "e1", 2),
            ],
        ),
        (
            "a wording after an imported wording",
            vec![with_entry("abc123", "alpha", &[1]), revised("abc123", 2)],
        ),
        (
            "a wording that repeats an imported wording",
            vec![with_entry("abc123", "alpha", &[1]), revised("abc123", 1)],
        ),
        (
            "a first wording of an imported entry that kept none",
            vec![with_entry("abc123", "alpha", &[]), revised("abc123", 1)],
        ),
        ("a charter", vec![charter("one")]),
        ("one charter twice", vec![charter("one"), charter("one")]),
        (
            "a charter after the import completed",
            vec![completed.clone(), charter("one")],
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

/// **A held imported entry that kept no wording takes its first wording**, as apply admits it.
#[test]
fn a_held_entry_with_no_wording_admits_its_first_wording() {
    let mut state = State::default();
    state.apply(&with_entry("abc123", "alpha", &[])).unwrap();
    let mut applied = state.clone();
    assert!(applied.apply(&revised("abc123", 1)).is_ok());
    assert!(state.check([&revised("abc123", 1)]).is_ok());
}

fn wrapped_by(run: &str, card: &str, agent: &str, closed_at: i64) -> SessionEvent {
    let SessionEvent::SessionImported(mut image) = with_entry(run, card, &[1]) else {
        unreachable!()
    };
    image.state = crate::session::SessionState::Wrapped;
    image.agent = Some(agent.into());
    image.entries[0].entry.at = at(closed_at);
    image.entries[0].entry.closing = true;
    SessionEvent::SessionImported(image)
}

/// **An agent's newest wrapped run is the one whose imported closing entry is latest**: the
/// runs an agent hosted come in through the import, and the read finds the newest of them.
#[test]
fn an_agents_newest_wrapped_run_is_read_from_the_imported_runs_it_hosted() {
    let images = [
        wrapped_by("abc123", "alpha", "gamma-agent", 9),
        wrapped_by("def456", "beta", "gamma-agent", 5),
        wrapped_by("ghi789", "kappa", "delta-agent", 20),
    ];
    let mut state = State::default();
    for image in &images {
        state.apply(image).unwrap();
    }
    // Worked out from the images alone: the latest closing entry among the agent's runs.
    let newest = images
        .iter()
        .filter_map(|event| match event {
            SessionEvent::SessionImported(image)
                if image.agent.as_deref() == Some("gamma-agent") =>
            {
                Some((image.entries[0].entry.at, image.started.card.0.clone()))
            }
            _ => None,
        })
        .max()
        .map(|(_, card)| card);
    let read = wrapped_by_agent(&state, "gamma-agent")
        .unwrap()
        .map(|run| run.id.0);
    assert_eq!(read, newest);
    assert_eq!(newest.as_deref(), Some("alpha"));
}
