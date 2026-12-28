//! Shapes that no call can write: the run is served, and the State names each one once.

use super::*;
use crate::session::EntryId;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a moment")
}

fn key(run: &RunId, verifier: &str) -> SessionEvent {
    SessionEvent::SessionKeyIssued {
        run: run.clone(),
        bot: ObjectId("obj-otto".into()),
        verifier: Verifier::of(verifier),
        minted_at: at(1),
    }
}

fn end(run: &RunId, verifier: &str) -> SessionEvent {
    SessionEvent::SessionKeyRetired {
        run: run.clone(),
        verifier: Verifier::of(verifier),
        by: RetiredBy::Wrapped,
        at: at(2),
        replaced_by: None,
    }
}

fn entry(run: &RunId, ordinal: u64) -> SessionEvent {
    SessionEvent::JournalEntryWritten {
        run: run.clone(),
        entry: EntryId(format!("e{ordinal}")),
        ordinal,
        at: at(3),
        on: None,
        text: "the choir meets".into(),
        beat: None,
        closing: false,
        closing_focus: None,
    }
}

fn wording(run: &RunId, wording_ordinal: u64) -> SessionEvent {
    SessionEvent::JournalEntryRevised {
        run: run.clone(),
        entry: EntryId("e1".into()),
        wording_ordinal,
        text: "the choir met".into(),
        touched: None,
        at: at(4),
    }
}

fn count(run: &RunId, chars: u64) -> SessionEvent {
    SessionEvent::ServedCounted {
        run: run.clone(),
        day: at(5).to_zoned(jiff::tz::TimeZone::UTC).date(),
        chars,
    }
}

#[test]
fn what_no_call_can_write_is_served_and_named_once() {
    let run = RunId("k7p3m9".into());
    let key = |verifier| key(&run, verifier);
    let sound = [
        entry(&run, 1),
        entry(&run, 2),
        wording(&run, 2),
        wording(&run, 3),
        end(&run, "one"),
        key("two"),
    ];
    let shapes: [(&str, Vec<SessionEvent>); 5] = [
        (
            "a new key while it still held one",
            vec![key("two"), key("three")],
        ),
        (
            "the end of a key it did not hold",
            vec![end(&run, "other"), end(&run, "one")],
        ),
        (
            "an entry out of its number",
            vec![entry(&run, 3), entry(&run, 9)],
        ),
        (
            "a wording out of its number",
            vec![entry(&run, 1), wording(&run, 3), wording(&run, 9)],
        ),
        (
            "a count past the largest number",
            vec![count(&run, u64::MAX), count(&run, 1), count(&run, 1)],
        ),
    ];
    for (shape, events) in [("", sound.to_vec())].into_iter().chain(shapes) {
        let mut state = State::default();
        for event in [key("one")].iter().chain(&events) {
            state.apply(event).expect("the start goes on");
        }
        let named: Vec<_> = state
            .odd
            .iter()
            .map(|(run, shape)| (run, shape.as_str()))
            .collect();
        let expected = [(&run, shape)]
            .into_iter()
            .filter(|(_, shape)| !shape.is_empty());
        assert_eq!(named, expected.collect::<Vec<_>>());
        assert!(state.run(&run.0).is_some(), "{shape}: the run is served");
    }
}

/// **A key opens one run**: a log that gives it to a second one is damaged, and stops the start.
#[test]
fn a_key_opens_one_run() {
    let (run, other) = (RunId("k7p3m9".into()), RunId("k7p3m8".into()));
    let mut state = State::default();
    state.apply(&key(&run, "one")).expect("a run");
    assert_eq!(
        state.apply(&key(&other, "one")),
        Err(ApplyError::Held(run.clone()))
    );
    state.apply(&key(&other, "two")).expect("another run");
    let taken = SessionEvent::SessionKeyRetired {
        run: other,
        verifier: Verifier::of("two"),
        by: RetiredBy::Resumed,
        at: at(2),
        replaced_by: Some(Verifier::of("one")),
    };
    assert_eq!(state.apply(&taken), Err(ApplyError::Held(run)));
}

/// **What an old log holds is read as it was written**: the rules of a write are asked of a
/// write, and never of what was saved before them.
#[test]
fn an_old_log_is_not_held_to_the_rules_of_a_write() {
    let run = RunId("k7p3m9".into());
    let mut state = State::default();
    state.apply(&key(&run, "one")).expect("a run");
    for (ordinal, text) in [(1, ""), (2, "  \n")] {
        assert!(
            crate::session::validate_entry(text).is_err(),
            "no call writes it today"
        );
        let mut said = entry(&run, ordinal);
        if let SessionEvent::JournalEntryWritten { text: held, .. } = &mut said {
            *held = text.into();
        }
        state.apply(&said).expect("the start goes on");
        assert_eq!(
            state.run(&run.0).expect("the run").entries[ordinal as usize - 1].text,
            text
        );
    }
    assert!(state.odd.is_empty());
}
