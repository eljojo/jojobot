//! What a log from before this build holds of runs, and how it is read.

use super::super::{
    ImportedCharter, ImportedCharterChange, ImportedEntry, ImportedHistory, ImportedKey,
    ImportedWording, Started,
};
use super::*;
use crate::log::sessions::{Imported, Unreadable};
use crate::session::EntryId;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_790_000_000 + second).expect("a moment")
}

fn run() -> RunId {
    RunId("k7p3m9".into())
}

fn bot() -> ObjectId {
    ObjectId("obj-otto".into())
}

fn started(run: &str) -> Started {
    Started {
        run: RunId(run.into()),
        card: SessionCardId(run.into()),
        bot: bot(),
        focus: "the choir".into(),
        started_at: at(0),
        timezone: None,
        started_on: None,
    }
}

fn image(run: &str) -> Imported {
    Imported {
        started: started(run),
        stored_sid: None,
        state: SessionState::Active,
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
    }
}

fn entry(at: Timestamp, touched: Option<Timestamp>) -> JournalEntry {
    JournalEntry {
        touched,
        ..JournalEntry::new(EntryId("e1".into()), "the choir meets", at, None)
    }
}

fn unreadable(ordinal: u64, at: Option<Timestamp>) -> Unreadable {
    Unreadable {
        run: run(),
        ordinal,
        at,
        raw: Vec::new(),
        why: "the row kept no values".into(),
    }
}

fn noted() -> SessionEvent {
    SessionEvent::SessionKeyIssued {
        run: run(),
        bot: bot(),
        verifier: Verifier::of("one"),
        minted_at: at(0),
    }
}

fn held(events: &[SessionEvent]) -> State {
    let mut state = State::default();
    for event in events {
        state.apply(event).expect("an old event applies");
    }
    state
}

/// **A change that could not be read keeps its number**, and the next change comes after it.
#[test]
fn a_change_after_an_unreadable_one_is_numbered_after_it() {
    for ordinal in [2, 7] {
        let state = held(&[
            noted(),
            SessionEvent::SessionStarted(started("k7p3m9")),
            SessionEvent::UnreadableSessionImported(unreadable(ordinal, None)),
            SessionEvent::SessionChanged {
                run: run(),
                change: Change::Focus("next".into()),
                at: at(1),
            },
        ]);
        let changes = &state.run("k7p3m9").expect("the run").changes;
        let numbers: Vec<_> = changes.iter().map(|change| change.ordinal).collect();
        assert_eq!(numbers, [1, ordinal as usize, ordinal as usize + 1]);
        let unknown = &changes[1];
        assert_eq!(
            (unknown.changed, &unknown.value, unknown.written_at),
            (None, &None, None)
        );
    }
}

/// **A stated clock is at least as late as every stamp an old log holds.**
#[test]
fn every_imported_stamp_advances_a_stated_clock() {
    let late = at(5 * 86_400);
    let day = late.to_zoned(jiff::tz::TimeZone::UTC).date();
    let in_image = |change: &dyn Fn(&mut Imported)| {
        let mut held = image("k7p3m9");
        change(&mut held);
        SessionEvent::SessionImported(Box::new(held))
    };
    let worded = |entry: JournalEntry, at: Timestamp, touched: Option<Timestamp>| {
        in_image(&move |held| {
            held.entries = vec![ImportedEntry {
                ordinal: 1,
                entry: entry.clone(),
                wordings: vec![ImportedWording {
                    ordinal: 1,
                    text: "the choir meets".into(),
                    touched,
                    at,
                }],
            }]
        })
    };
    let charter = |current, history| {
        SessionEvent::CharterImported(ImportedCharter {
            source: "choir".into(),
            bot: bot(),
            current,
            history,
        })
    };
    let change = ImportedCharterChange {
        ordinal: 1,
        by: bot(),
        run: None,
        at: late,
    };
    let sources = [
        ("started", in_image(&|held| held.started.started_at = late)),
        (
            "charter_told",
            in_image(&|held| held.charter_told = Some(late)),
        ),
        (
            "history",
            in_image(&|held| {
                held.history = vec![ImportedHistory {
                    ordinal: 1,
                    kind: None,
                    value: None,
                    at: Some(late),
                }]
            }),
        ),
        ("entry_at", worded(entry(late, None), at(0), None)),
        (
            "entry_touched",
            worded(entry(at(0), Some(late)), at(0), None),
        ),
        ("wording_at", worded(entry(at(0), None), late, None)),
        (
            "wording_touched",
            worded(entry(at(0), None), at(0), Some(late)),
        ),
        (
            "key_taken",
            in_image(&|held| {
                held.key = Some(ImportedKey {
                    verifier: Some(Verifier::of("one")),
                    retired: None,
                    taken_at: Some(late),
                })
            }),
        ),
        (
            "unreadable",
            in_image(&|held| held.unreadable = vec![unreadable(1, Some(late))]),
        ),
        ("charter_current", charter(Some((bot(), late)), Vec::new())),
        ("charter_history", charter(None, vec![change])),
    ];
    let missed: Vec<_> = sources
        .into_iter()
        .filter(|(_, event)| held(std::slice::from_ref(event)).newest_stamp_from(day) != Some(late))
        .map(|(source, _)| source)
        .collect();
    assert!(missed.is_empty(), "{missed:?}");

    let alone = held(&[
        noted(),
        SessionEvent::UnreadableSessionImported(unreadable(1, Some(late))),
    ]);
    assert_eq!(alone.newest_stamp_from(day), Some(late));
}

/// **An agent's newest wrapped run is the one whose imported closing entry is latest.**
#[test]
fn an_agents_newest_wrapped_run_is_the_one_whose_imported_story_is_latest() {
    let wrapped = |run: &str, agent: &str, closed: i64| {
        let mut held = image(run);
        (held.state, held.agent) = (SessionState::Wrapped, Some(agent.into()));
        held.entries = vec![ImportedEntry {
            ordinal: 1,
            entry: JournalEntry {
                closing: true,
                ..entry(at(closed), None)
            },
            wordings: Vec::new(),
        }];
        SessionEvent::SessionImported(Box::new(held))
    };
    let state = held(&[
        wrapped("alpha1", "gamma-agent", 9),
        wrapped("beta11", "gamma-agent", 5),
        wrapped("kappa1", "delta-agent", 20),
    ]);
    let newest = state.wrapped_by("gamma-agent", None).expect("a run");
    assert_eq!(newest.run.0, "alpha1");
}

/// **An imported entry that kept no wording takes a new one**, and what it said stays.
#[test]
fn an_imported_entry_with_no_wording_takes_one() {
    let mut old = image("k7p3m9");
    old.entries = vec![ImportedEntry {
        ordinal: 1,
        entry: entry(at(1), None),
        wordings: Vec::new(),
    }];
    let state = held(&[
        SessionEvent::SessionImported(Box::new(old)),
        SessionEvent::JournalEntryRevised {
            run: run(),
            entry: EntryId("e1".into()),
            wording_ordinal: 1,
            text: "the choir met".into(),
            touched: None,
            at: at(2),
        },
    ]);
    let entry = &state.run("k7p3m9").expect("the run").entries[0];
    let said: Vec<_> = entry.wordings().map(|wording| wording.text).collect();
    assert_eq!(said, ["the choir meets", "the choir met"]);
}

/// **An entry whose newest wording differs from its own text keeps both.** The entry reads its own
/// text, the wordings end with the newest one, and a later rewrite keeps it.
#[test]
fn an_imported_entry_whose_newest_wording_differs_keeps_it() {
    let worded = |ordinal, text: &str| ImportedWording {
        ordinal,
        text: text.into(),
        touched: None,
        at: at(ordinal as i64),
    };
    let mut old = image("k7p3m9");
    old.entries = vec![ImportedEntry {
        ordinal: 1,
        entry: entry(at(1), None),
        wordings: vec![
            worded(1, "the choir met"),
            worded(2, "the choir met at noon"),
        ],
    }];
    let imported = SessionEvent::SessionImported(Box::new(old));
    let read = |events: &[SessionEvent]| {
        let state = held(events);
        let entry = &state.run("k7p3m9").expect("the run").entries[0];
        let said: Vec<_> = entry
            .wordings()
            .map(|wording| (wording.revision, wording.text))
            .collect();
        (entry.text.clone(), said)
    };
    let worded_as = |revision, text: &str| (revision, text.to_string());

    let (text, said) = read(std::slice::from_ref(&imported));
    assert_eq!(text, "the choir meets");
    assert_eq!(
        said,
        [
            worded_as(1, "the choir met"),
            worded_as(2, "the choir met at noon")
        ]
    );

    let (text, said) = read(&[
        imported,
        SessionEvent::JournalEntryRevised {
            run: run(),
            entry: EntryId("e1".into()),
            wording_ordinal: 3,
            text: "the choir sang".into(),
            touched: None,
            at: at(3),
        },
    ]);
    assert_eq!(text, "the choir sang");
    assert_eq!(
        said,
        [
            worded_as(1, "the choir met"),
            worded_as(2, "the choir met at noon"),
            worded_as(3, "the choir sang")
        ]
    );
}

/// **An imported total and its days count on through a compaction.**
#[test]
fn an_imported_total_and_its_days_count_on_through_a_reset() {
    let (first, second) = (jiff::civil::date(2026, 9, 1), jiff::civil::date(2026, 9, 2));
    let mut old = image("k7p3m9");
    (old.served_total, old.served_days) = (7, vec![(first, 6)]);
    old.history = vec![ImportedHistory {
        ordinal: 1,
        kind: Some("served_reset".into()),
        value: Some("4".into()),
        at: Some(at(1)),
    }];
    let counted = |day, chars| SessionEvent::ServedCounted {
        run: run(),
        day,
        chars,
    };
    let state = held(&[
        SessionEvent::SessionImported(Box::new(old)),
        counted(first, 3),
        SessionEvent::ServedReset {
            run: run(),
            previous_total: 10,
            at: at(2),
        },
        counted(second, 2),
    ]);
    let kept = state.run("k7p3m9").expect("the run");
    assert_eq!(kept.served, 2);
    assert_eq!(kept.served_on, [(first, 9), (second, 2)].into());
    let resets: Vec<_> = kept.resets.iter().map(|reset| reset.total).collect();
    assert_eq!(resets, [4, 10]);
    assert_eq!(kept.served_lifetime(), 16);
}

/// **A total the old store kept with no day stays a total**: no day is made up for it.
#[test]
fn an_imported_baseline_counts_and_invents_no_day() {
    let state = held(&[
        noted(),
        SessionEvent::ServedBaselineImported {
            run: run(),
            chars: 17,
        },
    ]);
    let kept = state.run("k7p3m9").expect("the run");
    assert_eq!((kept.served, kept.served_on.len()), (17, 0));
}
