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

    let board = find(&state, &bot, now, None).unwrap();
    assert_eq!(board.abandoned, vec![stale.0.clone()], "{board:?}");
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
            crate::session::read_state(start.state, start.last_beat, start.last_beat_on, now, None),
        )
    };
    let abandoned = SessionState::Abandoned;
    assert_eq!(read(&quiet), (abandoned, abandoned, abandoned));
    let active = SessionState::Active;
    assert_eq!(read(&fresh), (active, active, active));
}

/// **The day a run is told it is in counts as a beat on that day.** A resume states the day it
/// happens on, so a run resumed on a later day does not read quiet for the days before it.
#[test]
fn the_day_a_run_is_told_it_is_in_is_its_newest_beat_day() {
    let (mut state, mut events) = ready();
    let run = start(&mut state, &mut events, "abc123", 0);
    let first = jiff::civil::date(2026, 3, 1);
    let later = jiff::civil::date(2026, 3, 9);
    assert_eq!(
        crate::log::sessions::session(&state, &run)
            .unwrap()
            .last_beat_on(),
        None
    );
    for day in [first, later] {
        let plan = super::super::prepare_stated_day(&state, &run, Some(day), at(60)).unwrap();
        keep(&mut state, &mut events, plan);
        let read = crate::log::sessions::session(&state, &run).unwrap();
        assert_eq!(read.last_beat_on(), Some(day));
    }
}
