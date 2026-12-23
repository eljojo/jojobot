use super::*;
use crate::log::ObjectId;
use crate::log::{RunId, SessionCardId};

pub(super) fn at(n: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_790_000_000 + n).unwrap()
}

pub(super) fn started() -> Started {
    Started {
        run: RunId("abc123".into()),
        card: SessionCardId("alpha".into()),
        bot: ObjectId("alpha".into()),
        focus: "working".into(),
        started_at: at(0),
        timezone: Some("UTC".into()),
        started_on: Some(jiff::civil::date(2026, 9, 1)),
    }
}

pub(super) fn hash(letter: char) -> Verifier {
    Verifier::try_from(letter.to_string().repeat(64)).unwrap()
}

pub(super) fn ready() -> (State, Vec<SessionEvent>) {
    let mut state = State::default();
    let decision = prepare_import_complete(&state).unwrap();
    let mut events = Vec::new();
    keep(&mut state, &mut events, decision);
    (state, events)
}

pub(super) fn keep<T>(
    state: &mut State,
    events: &mut Vec<SessionEvent>,
    decision: Prepared<T>,
) -> T {
    for event in decision.events {
        let encoded = serde_json::to_vec(&event).unwrap();
        let decoded: SessionEvent = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, event);
        state.apply(&event).expect("a prepared event applies");
        events.push(event);
    }
    assert_eq!(*state, State::replay(events.iter()).unwrap());
    let bytes = serde_json::to_vec(state).unwrap();
    let back: State = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(*state, back);
    for run in all_sessions(state).unwrap() {
        assert_eq!(session_by_card(state, &run.id).unwrap(), run);
        assert_eq!(run_named(state, &run.run.0).unwrap(), Some(run.clone()));
        let written = events
            .iter()
            .filter(|e| {
                matches!(e,
            SessionEvent::JournalEntryWritten { run: held, .. } if held == &run.run)
            })
            .count();
        assert_eq!(run.entries.len(), written);
        let mut total = 0u128;
        for event in events.iter() {
            match event {
                SessionEvent::ServedCounted {
                    run: held, chars, ..
                }
                | SessionEvent::ServedBaselineImported { run: held, chars }
                    if held == &run.run =>
                {
                    total += u128::from(*chars)
                }
                SessionEvent::ServedReset {
                    run: held,
                    previous_total,
                    ..
                } if held == &run.run => total -= u128::from(*previous_total),
                _ => {}
            }
        }
        assert_eq!(u128::from(run.served_chars), total);
    }
    let expected_calls = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::UsageCounted { increments, .. } => Some(u128::from(*increments)),
            _ => None,
        })
        .sum::<u128>();
    assert_eq!(
        call_counts(state)
            .unwrap()
            .iter()
            .map(|c| u128::from(c.count))
            .sum::<u128>(),
        expected_calls
    );
    decision.answer
}

pub(super) fn began() -> (State, Vec<SessionEvent>) {
    let (mut state, mut events) = ready();
    let decision = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, decision);
    (state, events)
}

pub(super) fn issue(run: &str, bot: &str, letter: char) -> IssueKey {
    IssueKey {
        run: RunId(run.into()),
        bot: ObjectId(bot.into()),
        verifier: hash(letter),
        minted_at: at(0),
        timezone: Some("UTC".into()),
        day: Some(jiff::civil::date(2026, 9, 1)),
    }
}

#[test]
fn sessions_family_verifiers_are_hashes_in_the_serde_codec() {
    for invalid in ["not-a-hash".to_string(), "a".repeat(63), "A".repeat(64)] {
        assert!(Verifier::try_from(invalid.clone()).is_err());
        assert!(serde_json::from_value::<Verifier>(serde_json::json!(invalid)).is_err());
    }
    let verifier = hash('a');
    assert_eq!(
        serde_json::to_value(&verifier).unwrap(),
        serde_json::json!("a".repeat(64))
    );
    let event = SessionEvent::SessionKeyIssued {
        run: RunId("abc123".into()),
        bot: ObjectId("alpha".into()),
        verifier,
        minted_at: at(0),
    };
    assert_eq!(event.kind(), "SessionKeyIssued");
    assert!(
        serde_json::to_value(&event)
            .unwrap()
            .get("SessionKeyIssued")
            .is_some()
    );
    assert_eq!(
        SessionEvent::SessionsImportCompleted.kind(),
        "SessionsImportCompleted"
    );
}

#[test]
fn sessions_family_starts_a_run_and_replays_its_decision() {
    let mut state = State::default();
    state.apply(&SessionEvent::SessionsImportCompleted).unwrap();
    let decision = prepare_start(&state, started()).expect("a valid session starts after import");
    assert_eq!(decision.events.len(), 1);
    assert!(state.runs.is_empty(), "preparing changes no State");
    state.apply(&decision.events[0]).unwrap();
    assert_eq!(
        session(&state, &RunId("abc123".into())).unwrap().bot,
        ObjectId("alpha".into())
    );
}

/// A snapshot holds a copy while it encodes, so a run that starts then pays for what the copy
/// does not share.
#[test]
fn a_copy_changed_by_one_start_shares_the_runs_it_did_not_change() {
    let start = |n: usize| {
        SessionEvent::SessionStarted(Started {
            run: RunId(format!("run{n}")),
            card: SessionCardId(format!("card{n}")),
            ..started()
        })
    };
    let held = 500;
    let state = State::replay(&(0..held).map(start).collect::<Vec<_>>()).unwrap();
    let mut changed = state.clone();
    changed.apply(&start(held)).unwrap();
    assert_eq!((state.runs.len(), changed.runs.len()), (held, held + 1));
    let copied = (state.runs.iter())
        .filter(|(id, row)| !std::ptr::eq(*row, &changed.runs[*id]))
        .count();
    assert!(copied * 4 < held, "one start copied {copied} of {held}");
}

#[test]
fn stated_clock_session_sources() {
    use crate::session::{EntryId, JournalEntry, RetiredBy};
    let run = RunId("abc123".into());
    let late = at(10);
    let day = late.to_zoned(jiff::tz::TimeZone::UTC).date();
    let mut failed_sources = Vec::new();
    for source in [
        "started",
        "charter_told",
        "history",
        "entry_at",
        "entry_touched",
        "wording_at",
        "wording_touched",
        "key_minted",
        "key_taken",
        "key_retired",
        "charter",
        "imported_charter_current",
        "imported_charter_history",
        "unreadable",
    ] {
        let mut state = State::default();
        match source {
            "started" | "charter_told" | "entry_at" | "entry_touched" | "wording_at"
            | "wording_touched" | "key_taken" => {
                let SessionEvent::SessionImported(mut image) =
                    super::check_tests::imported("abc123", "alpha")
                else {
                    unreachable!()
                };
                match source {
                    "started" => image.started.started_at = late,
                    "charter_told" => image.charter_told = Some(late),
                    "key_taken" => {
                        image.key = Some(ImportedKey {
                            verifier: Some(hash('a')),
                            retired: None,
                            taken_at: Some(late),
                        })
                    }
                    _ => image.entries.push(ImportedEntry {
                        ordinal: 1,
                        entry: JournalEntry {
                            id: EntryId("alpha".into()),
                            at: if source == "entry_at" { late } else { at(0) },
                            on: None,
                            text: "alpha".into(),
                            touched: (source == "entry_touched").then_some(late),
                            beat: None,
                            closing: false,
                            closing_focus: None,
                        },
                        // The importer preserves the entry and wording columns separately,
                        // including older rows whose values differ.
                        wordings: vec![ImportedWording {
                            ordinal: 1,
                            text: "alpha".into(),
                            at: if source == "wording_at" { late } else { at(0) },
                            touched: (source == "wording_touched").then_some(late),
                        }],
                    }),
                }
                state.apply(&SessionEvent::SessionImported(image)).unwrap();
            }
            "imported_charter_current" | "imported_charter_history" => {
                state
                    .apply(&SessionEvent::CharterImported(ImportedCharter {
                        source: "alpha".into(),
                        bot: ObjectId("alpha".into()),
                        current: (source == "imported_charter_current")
                            .then(|| (ObjectId("beta".into()), late)),
                        history: if source == "imported_charter_history" {
                            vec![ImportedCharterChange {
                                ordinal: 1,
                                by: ObjectId("beta".into()),
                                run: Some(run.clone()),
                                at: late,
                            }]
                        } else {
                            vec![]
                        },
                    }))
                    .unwrap();
                // A later log position may carry an older stated-clock stamp. The live
                // notice overwrites charters, while the imported observation stays held.
                if source == "imported_charter_current" {
                    state.apply(&SessionEvent::SessionsImportCompleted).unwrap();
                    for event in prepare_charter_change(
                        &state,
                        ObjectId("alpha".into()),
                        ObjectId("beta".into()),
                        at(0),
                    )
                    .unwrap()
                    .events
                    {
                        state.apply(&event).unwrap();
                    }
                }
            }
            "unreadable" => {
                let SessionEvent::SessionImported(mut image) =
                    super::check_tests::imported("abc123", "alpha")
                else {
                    unreachable!()
                };
                image.unreadable.push(Unreadable {
                    run: image.started.run.clone(),
                    ordinal: 1,
                    at: Some(late),
                    raw: [
                        ("changed", None),
                        ("ordinal", Some("1".into())),
                        ("session", Some(image.started.card.0.clone())),
                        ("value", None),
                        ("written_at", Some(late.to_string())),
                    ]
                    .into_iter()
                    .map(|(column, value)| RawCell {
                        column: column.into(),
                        value,
                    })
                    .collect(),
                    why: "the legacy change has no readable kind and time".into(),
                });
                state.apply(&SessionEvent::SessionImported(image)).unwrap();
            }
            _ => {
                state.apply(&SessionEvent::SessionsImportCompleted).unwrap();
                if source == "history" {
                    for event in prepare_start(&state, started()).unwrap().events {
                        state.apply(&event).unwrap();
                    }
                    for event in prepare_focus(&state, &run, "next", late).unwrap().events {
                        state.apply(&event).unwrap();
                    }
                } else if source == "charter" {
                    for event in prepare_charter_change(
                        &state,
                        ObjectId("alpha".into()),
                        ObjectId("beta".into()),
                        late,
                    )
                    .unwrap()
                    .events
                    {
                        state.apply(&event).unwrap();
                    }
                } else {
                    let mut new = issue("abc123", "alpha", 'a');
                    if source == "key_minted" {
                        new.minted_at = late;
                    }
                    for event in prepare_issue_key(&state, new).unwrap().events {
                        state.apply(&event).unwrap();
                    }
                    if source == "key_retired" {
                        for event in prepare_retire_key(
                            &state,
                            &run,
                            &hash('a'),
                            RetiredBy::Wrapped,
                            late,
                            None,
                        )
                        .unwrap()
                        .events
                        {
                            state.apply(&event).unwrap();
                        }
                    }
                }
            }
        }
        let newest = state.newest_stamp_from(day);
        let restored: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let restored_newest = restored.newest_stamp_from(day);
        let next_day = state.newest_stamp_from(day.tomorrow().unwrap());
        // Run every row so a grouped guard break reports each independent source.
        if std::panic::catch_unwind(|| {
            assert_eq!(newest, Some(late), "source {source}");
            assert_eq!(restored_newest, Some(late), "restored source {source}");
            assert_eq!(next_day, None, "old source {source}");
        })
        .is_err()
        {
            failed_sources.push(source);
        }
    }
    assert!(
        failed_sources.is_empty(),
        "failed clock sources: {failed_sources:?}"
    );
}

#[test]
fn stated_clock_session_lease_is_excluded() {
    let mut state = State::default();
    let stamp = at(10);
    // The lease overlay is outside the event stream; there is no lease event.
    state
        .leases
        .insert(ObjectId("alpha".into()), (RunId("abc123".into()), stamp));
    assert_eq!(
        state.newest_stamp_from(stamp.to_zoned(jiff::tz::TimeZone::UTC).date()),
        None
    );
}
