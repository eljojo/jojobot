use super::super::tests::{at, hash, keep, ready, started};
use super::*;
use crate::log::{ObjectId, RunId, SessionCardId};

fn start(
    state: &mut State,
    events: &mut Vec<super::super::SessionEvent>,
    name: &str,
    when: i64,
) -> RunId {
    let mut next = started();
    next.run = RunId(name.into());
    next.card = SessionCardId(name.into());
    next.started_at = at(when);
    next.started_on = None;
    let plan = super::super::prepare_start(state, next).unwrap();
    keep(state, events, plan)
}

/// **A run quiet past the limit reads as abandoned and is offered back, and nothing is written
/// for it.** The paired half: a run begun a moment ago stays live.
#[test]
fn a_quiet_run_reads_as_abandoned_and_is_offered_with_nothing_written() {
    let (mut state, mut events) = ready();
    let stale = start(&mut state, &mut events, "abc123", 0);
    let day = jiff::SignedDuration::from_hours(25).as_secs();
    let fresh = start(&mut state, &mut events, "abc124", day);
    let bot = ObjectId("alpha".into());
    let now = at(day + 60);
    let written = events.len();

    let board = find(&state, &Default::default(), &bot, now, None).unwrap();
    assert_eq!(
        board.live.iter().map(|run| &run.run).collect::<Vec<_>>(),
        vec![&fresh]
    );
    let offered = board.offerable.expect("the quiet run is offered back");
    assert_eq!(offered.run, stale);
    assert_eq!(offered.state, SessionState::Abandoned);
    assert_eq!(events.len(), written, "reading the board wrote nothing");
    assert_eq!(
        crate::log::sessions::session(&state, &stale).unwrap().state,
        SessionState::Active,
        "the record is as the run left it"
    );
    let _ = hash('a');
}

/// **Every reader of a run's state answers from one function.** A full run, a summary and a
/// run start of the same quiet run read the same state, and a run that began a moment ago reads
/// active.
#[test]
fn a_run_reads_one_state_whichever_shape_reads_it() {
    let (mut state, mut events) = ready();
    let quiet = start(&mut state, &mut events, "abc123", 0);
    let day = jiff::SignedDuration::from_hours(25).as_secs();
    let fresh = start(&mut state, &mut events, "abc124", day);
    let now = at(day + 60);
    let bot = ObjectId("alpha".into());

    let read = |run: &RunId| {
        let full = crate::log::sessions::session(&state, run).unwrap();
        let summary = crate::log::sessions::summaries_of(&state, &bot)
            .unwrap()
            .into_iter()
            .find(|summary| &summary.run == run)
            .unwrap();
        let starts = crate::log::sessions::run_starts(&state, Some(&bot));
        let start = starts
            .iter()
            .find(|start| start.started_at == full.started_at)
            .unwrap();
        (
            full.read_state(now, None),
            summary.read_state(now, None),
            crate::session::read_state(
                start.state,
                start.last_beat,
                start.last_beat_on,
                start.stated_day,
                now,
            ),
        )
    };
    let abandoned = SessionState::Abandoned;
    assert_eq!(read(&quiet), (abandoned, abandoned, abandoned));
    let active = SessionState::Active;
    assert_eq!(read(&fresh), (active, active, active));
}

/// **Stating a day is not a beat; a resume is a beat on the day it states.**
#[test]
fn a_stated_day_is_no_beat_day_and_a_resume_is() {
    let (mut state, mut events) = ready();
    let run = start(&mut state, &mut events, "abc123", 0);
    let later = jiff::civil::date(2026, 3, 9);
    let beat_day = |state: &State| {
        crate::log::sessions::session(state, &run)
            .unwrap()
            .last_beat_on()
    };
    assert_eq!(beat_day(&state), None);
    let plan = super::super::prepare_stated_day(&state, &run, Some(later), at(60)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(beat_day(&state), None, "a stated day moves no beat");
    let plan = super::super::prepare_rekey(
        &state,
        &run,
        crate::session::RetiredBy::Resumed,
        hash('b'),
        at(120),
        Some(later),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(beat_day(&state), Some(later));
}
