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
