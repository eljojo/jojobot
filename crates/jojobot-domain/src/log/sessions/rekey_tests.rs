use super::tests::{at, hash, issue, keep, ready, started};
use super::*;
use crate::log::RunId;
use crate::session::{EntryId, NewEntry, RetiredBy, SessionError, SessionState};

fn keyed() -> (State, Vec<SessionEvent>, RunId) {
    let (mut state, mut events) = ready();
    let plan = prepare_issue_key(&state, issue("abc123", "alpha", 'a')).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, plan);
    (state, events, RunId("abc123".into()))
}

/// **A resume rekeys a stopped run in one event**: the old key stops opening it, the new one
/// opens it, and the trail says it was a resume. The run is closed, so the rekey does not wait
/// for it to take writes.
#[test]
fn a_resume_rekeys_a_stopped_run_and_the_old_key_stops_opening_it() {
    let (mut state, mut events, run) = keyed();
    let plan = prepare_close(&state, &run, SessionState::Abandoned, None, at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_rekey(&state, &run, RetiredBy::Resumed, hash('b'), at(2), None).unwrap();
    assert_eq!(plan.events.len(), 1, "one event rotates the key");
    keep(&mut state, &mut events, plan);
    assert_eq!(resolve_verifier(&state, &hash('a'), at(3)), None);
    assert_eq!(resolve_verifier(&state, &hash('b'), at(3)), Some(&run));
    let view = session(&state, &run).unwrap();
    assert_eq!(view.key_trail.retired.unwrap().by, RetiredBy::Resumed);
    assert_eq!(view.key_trail.taken_at, Some(at(2)));
    // The key a run already holds is never handed to a second run.
    assert!(prepare_rekey(&state, &run, RetiredBy::Resumed, hash('b'), at(4), None).is_err());
}

/// **A card from before keys existed holds none, and a resume gives it one.**
#[test]
fn a_run_that_holds_no_key_is_given_the_new_one() {
    let (mut state, mut events) = ready();
    let plan = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, plan);
    let run = RunId("abc123".into());
    let plan = prepare_rekey(&state, &run, RetiredBy::Resumed, hash('b'), at(2), None).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(resolve_verifier(&state, &hash('b'), at(3)), Some(&run));
}

/// **The use of a wrap code opens the window and hands the run a key together.** A wrong code
/// refuses the whole of it and leaves the window offered, so the right code is still good.
#[test]
fn a_wrap_code_opens_the_window_and_gives_the_run_a_key_together() {
    let (mut state, mut events, run) = keyed();
    let plan = prepare_close(&state, &run, SessionState::Wrapped, None, at(1)).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_wrap_window(&state, &run, Window::Offered(hash('c')), at(2)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        resolve_verifier(&state, &hash('a'), at(3)),
        None,
        "the wrap took the key away"
    );

    assert!(prepare_reopen_by_wrap_code(&state, &run, hash('d'), hash('b'), at(3)).is_err());
    assert_eq!(
        session(&state, &run).unwrap().window,
        Window::Offered(hash('c'))
    );

    let plan = prepare_reopen_by_wrap_code(&state, &run, hash('c'), hash('b'), at(3)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        session(&state, &run).unwrap().window,
        Window::Open(hash('c'))
    );
    assert_eq!(resolve_verifier(&state, &hash('b'), at(4)), Some(&run));
    assert!(session(&state, &run).unwrap().takes_writes());
}

/// **A run that states a day far past its last beat is quiet by that day**, however fresh the
/// clock reads. Stating a day is not a beat, so it cannot take the run back; only a resume does,
/// on the day it states.
#[test]
fn a_run_quiet_by_its_stated_day_refuses_every_write_until_a_resume() {
    let (mut state, mut events, run) = keyed();
    let later = jiff::civil::date(2026, 9, 9);
    let refused_closed = |result: Result<_, SessionError>| {
        assert!(
            matches!(
                result,
                Err(SessionError::Closed {
                    state: SessionState::Abandoned,
                    ..
                })
            ),
            "{:?}",
            result.err()
        );
    };
    let plan = prepare_stated_day(&state, &run, Some(later), at(10)).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        session(&state, &run).unwrap().last_beat_on(),
        Some(jiff::civil::date(2026, 9, 1)),
        "stating a day is not a beat"
    );

    let entry = || NewEntry::manual("back again", at(60), None);
    refused_closed(prepare_append(&state, &run, EntryId("alpha".into()), entry()).map(|_| ()));
    refused_closed(
        prepare_stated_day(&state, &run, Some(jiff::civil::date(2026, 9, 20)), at(70)).map(|_| ()),
    );

    let plan = prepare_rekey(
        &state,
        &run,
        RetiredBy::Resumed,
        hash('b'),
        at(80),
        Some(later),
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().last_beat_on(), Some(later));
    let plan = prepare_append(&state, &run, EntryId("alpha".into()), entry()).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().entries.len(), 1);
}

/// **A resume that states no day takes a run with a stated day back on the day it already
/// holds**, so it does not read quiet straight after the resume.
#[test]
fn a_resume_with_no_day_takes_back_a_run_that_stated_one() {
    let (mut state, mut events, run) = keyed();
    let later = jiff::civil::date(2026, 9, 9);
    let plan = prepare_stated_day(&state, &run, Some(later), at(10)).unwrap();
    keep(&mut state, &mut events, plan);
    let entry = || NewEntry::manual("back again", at(60), None);
    assert!(prepare_append(&state, &run, EntryId("alpha".into()), entry()).is_err());

    let plan = prepare_rekey(&state, &run, RetiredBy::Resumed, hash('b'), at(80), None).unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_append(&state, &run, EntryId("alpha".into()), entry()).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().last_beat_on(), Some(later));
}

/// **Only a pick-up of a run that exists counts as a beat.** The first key of a run that has not
/// started is no pick-up and leaves `taken_at` unset; a resume sets it.
#[test]
fn only_a_pick_up_of_an_existing_run_sets_taken_at() {
    let (mut state, mut events) = ready();
    let plan = prepare_issue_key(&state, issue("abc123", "alpha", 'a')).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(
        state.keys.get(&RunId("abc123".into())).unwrap().taken_at,
        None
    );
    let plan = prepare_start(&state, started()).unwrap();
    keep(&mut state, &mut events, plan);
    let run = RunId("abc123".into());
    let plan = prepare_rekey(&state, &run, RetiredBy::Resumed, hash('b'), at(5), None).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(state.keys.get(&run).unwrap().taken_at, Some(at(5)));
}

/// **A run's first write starts it and keeps the charter it was handed**, and the same call
/// again decides nothing: the run exists and is not started twice.
#[test]
fn a_first_write_starts_the_run_and_keeps_its_charter_and_a_second_decides_nothing() {
    let (mut state, mut events) = ready();
    let told = at(5);
    let plan = prepare_begin(&state, started(), told).unwrap();
    assert_eq!(plan.events.len(), 2, "the start and the charter moment");
    let run = keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().charter_told_at, Some(told));

    let again = prepare_begin(&state, started(), at(9)).unwrap();
    assert!(
        again.events.is_empty(),
        "a run already started decides nothing"
    );
    assert_eq!(
        session(&state, &run).unwrap().charter_told_at,
        Some(told),
        "and the charter moment stands"
    );
}

/// **A run never handed its charter keeps the marker as the value and its own start as the
/// moment the change was written**: the history of the run never reads as written in 1970.
#[test]
fn a_run_never_told_its_charter_writes_the_change_at_its_start() {
    let (mut state, mut events) = ready();
    let plan = prepare_begin(&state, started(), crate::session::NEVER_TOLD).unwrap();
    let run = keep(&mut state, &mut events, plan);
    let told: Vec<_> = session_history(&state, &run)
        .unwrap()
        .into_iter()
        .filter(|change| change.changed == Some(crate::session::history::ChangeKind::CharterTold))
        .collect();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].written_at, Some(at(0)));
    assert_eq!(told[0].value.as_deref(), Some("1970-01-01T00:00:00Z"));
}

/// **A run that went quiet refuses a write on its old key, and a resume lets it write again.**
/// The resume takes the run back at a moment, which is its newest beat.
#[test]
fn a_quiet_run_refuses_a_write_until_a_resume_takes_it_back() {
    let (mut state, mut events, run) = keyed();
    let day = jiff::SignedDuration::from_hours(25).as_secs();
    let late = || NewEntry::manual("back again", at(day + 60), None);

    let refused = prepare_append(&state, &run, EntryId("alpha".into()), late());
    assert!(
        matches!(
            refused,
            Err(SessionError::Closed {
                state: SessionState::Abandoned,
                ..
            })
        ),
        "{refused:?}"
    );

    let plan = prepare_rekey(
        &state,
        &run,
        RetiredBy::Resumed,
        hash('b'),
        at(day + 30),
        None,
    )
    .unwrap();
    keep(&mut state, &mut events, plan);
    let plan = prepare_append(&state, &run, EntryId("alpha".into()), late()).unwrap();
    keep(&mut state, &mut events, plan);
    assert_eq!(session(&state, &run).unwrap().entries.len(), 1);
}
