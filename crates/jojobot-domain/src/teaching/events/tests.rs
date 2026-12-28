use super::*;

fn run(name: &str) -> RunId {
    RunId(name.into())
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a moment")
}

fn recorded(name: &str, lesson: &str, second: i64) -> TeachingEvent {
    TeachingEvent::Recorded {
        run: run(name),
        domain: lesson.into(),
        taught_at: at(second),
    }
}

fn after(events: &[TeachingEvent]) -> State {
    let mut state = State::default();
    events.iter().for_each(|event| state.apply(event));
    state
}

/// **A lesson is told to the run it was told to**, and to no other. Told again, it is the same.
#[test]
fn a_run_was_told_what_the_log_says_it_was_told() {
    let once = after(&[recorded("homer", "claims", 1)]);
    assert!(once.told(&run("homer"), "claims"));
    assert!(!once.told(&run("homer"), "rhythms"));
    assert!(!once.told(&run("marge"), "claims"));
    let again = after(&[
        recorded("homer", "claims", 1),
        recorded("homer", "claims", 1),
    ]);
    assert_eq!(again, once);
}

/// **A run that lost its context is told everything again**, and no other run is.
#[test]
fn a_cleared_run_was_told_nothing_and_the_others_keep_theirs() {
    let state = after(&[
        recorded("homer", "claims", 1),
        recorded("homer", "rhythms", 2),
        recorded("marge", "claims", 3),
        TeachingEvent::Cleared { run: run("homer") },
    ]);
    assert!(!state.told(&run("homer"), "claims"));
    assert!(state.told(&run("marge"), "claims"));
    assert_eq!(state.all().keys().collect::<Vec<_>>(), [&run("marge")]);
}

/// **The newest lesson dates the newest write**, whatever was forgotten since and whatever order
/// the lessons came in.
#[test]
fn the_newest_lesson_outlives_the_run_that_forgot_it() {
    let state = after(&[
        recorded("homer", "claims", 9),
        recorded("marge", "claims", 4),
        TeachingEvent::Cleared { run: run("homer") },
    ]);
    assert_eq!(state.newest(), Some(at(9)));
    assert_eq!(State::default().newest(), None);
}
