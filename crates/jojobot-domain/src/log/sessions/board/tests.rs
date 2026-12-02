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

/// **A boot closes the stale run and offers it back, and a read that writes nothing says the
/// same.** The paired half: a run begun a moment ago stays live and is not swept.
#[test]
fn a_boot_closes_the_stale_run_and_offers_it_and_a_read_decides_the_same() {
    let (mut state, mut events) = ready();
    let stale = start(&mut state, &mut events, "abc123", 0);
    let day = jiff::SignedDuration::from_hours(25).as_secs();
    let fresh = start(&mut state, &mut events, "abc124", day);
    let bot = ObjectId("alpha".into());
    let now = at(day + 60);

    let looked = find_without_sweeping(&state, &bot, now, None).unwrap();
    assert_eq!(looked.swept, vec![stale.clone()], "{looked:?}");

    let plan = sweep_and_find(&state, &bot, now, None).unwrap();
    assert_eq!(plan.events.len(), 1, "one run is closed");
    let board = keep(&mut state, &mut events, plan);
    assert_eq!(
        board.swept, looked.swept,
        "the read decided what the sweep did"
    );
    assert_eq!(
        board.live.iter().map(|run| &run.run).collect::<Vec<_>>(),
        vec![&fresh]
    );
    assert_eq!(board.offerable.map(|run| run.run), Some(stale.clone()));
    assert_eq!(
        crate::log::sessions::session(&state, &stale).unwrap().state,
        SessionState::Abandoned,
        "the sweep closed it"
    );
    let _ = hash('a');
}
