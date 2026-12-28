use super::*;
use crate::request::{KEPT_FOR, Request as Asked};

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a moment")
}

fn bot(id: &str) -> ObjectId {
    ObjectId(id.into())
}

fn id(id: &str) -> RequestId {
    RequestId::parse(id).expect("an id")
}

/// The write `verb` made under the id `r1`.
fn spent(by: &str, verb: &str, second: i64) -> Commit {
    let caller = crate::memory::EntityId("bot:gamma".into());
    let asked = Asked {
        bot: caller,
        id: id("r1"),
        verb: verb.into(),
        digest: format!("digest of {verb}"),
    };
    Commit::of(&asked, bot(by), format!("{verb} landed"), at(second))
}

fn after(events: &[LedgerEvent]) -> State {
    let mut state = State::default();
    events.iter().for_each(|event| state.apply(event));
    state
}

fn receipt(commit: &Commit, words: &str) -> LedgerEvent {
    LedgerEvent::RequestReceiptRecorded {
        key: commit.request.key.clone(),
        receipt: words.into(),
    }
}

#[test]
fn an_id_answers_what_it_was_spent_on_and_the_receipt_once_it_is_kept() {
    let commit = spent("k1", "capture", 100);
    let state = after(&[LedgerEvent::RequestCommitted(commit.clone())]);
    assert_eq!(state.lookup(&bot("k1"), &id("r1"), at(101)), Some(&commit));
    assert_eq!(
        state.lookup(&bot("k2"), &id("r1"), at(101)),
        None,
        "an id is its bot's own"
    );

    let state = after(&[
        LedgerEvent::RequestCommitted(commit.clone()),
        receipt(&commit, "{}"),
    ]);
    let held = state
        .lookup(&bot("k1"), &id("r1"), at(101))
        .expect("still kept");
    assert_eq!(held.receipt.as_deref(), Some("{}"));
}

#[test]
fn an_id_is_kept_for_the_window_and_not_one_second_longer() {
    let commit = spent("k1", "capture", 100);
    let last = commit.written_at + KEPT_FOR;
    let mut state = after(&[LedgerEvent::RequestCommitted(commit)]);
    let one = jiff::SignedDuration::from_secs(1);
    assert!(state.lookup(&bot("k1"), &id("r1"), last).is_some());
    assert!(state.lookup(&bot("k1"), &id("r1"), last + one).is_none());

    // The state lets go of it when the first event past the window arrives.
    let later = spent("k2", "capture", (last + one).as_second());
    state.apply(&LedgerEvent::RequestCommitted(later));
    assert_eq!((state.requests.len(), state.kept_to.len()), (1, 1));
}

#[test]
fn a_late_receipt_of_an_earlier_use_does_not_reach_the_later_one() {
    let (first, second) = (spent("k1", "capture", 100), spent("k1", "journal", 500_000));
    assert_ne!(
        first.request.key, second.request.key,
        "each use has its own key"
    );
    let state = after(&[
        LedgerEvent::RequestCommitted(first.clone()),
        LedgerEvent::RequestCommitted(second.clone()),
        receipt(&first, "late"),
    ]);
    assert_eq!(
        state.lookup(&bot("k1"), &id("r1"), at(500_001)),
        Some(&second)
    );
    assert_eq!(
        state.kept_to.len(),
        1,
        "the first use is not kept beside it"
    );
}

#[test]
fn an_app_attempt_is_kept_by_its_app_and_its_key() {
    let key = AppKey {
        app_id: "scale".into(),
        event_key: "e1".into(),
    };
    let attempt = AppAttempt {
        key: key.clone(),
        digest: "d".into(),
        landed: "l".into(),
        written_at: at(100),
    };
    let state = after(&[LedgerEvent::AppAttemptCommitted(attempt.clone())]);
    assert_eq!(state.app(&key), Some(&attempt));
    let other = AppKey {
        app_id: "clock".into(),
        ..key
    };
    assert_eq!(state.app(&other), None);
}

/// A snapshot is read back as the state that was written into it.
#[test]
fn the_state_survives_its_stored_form() {
    let commit = spent("k1", "capture", 100);
    let state = after(&[
        LedgerEvent::RequestCommitted(commit.clone()),
        receipt(&commit, "{}"),
    ]);
    let stored = serde_json::to_string(&state).expect("it is written");
    assert_eq!(
        serde_json::from_str::<State>(&stored).expect("it is read"),
        state
    );
}

#[test]
fn a_receipt_that_comes_before_its_write_is_not_kept() {
    let commit = spent("k1", "capture", 100);
    let state = after(&[
        receipt(&commit, "early"),
        LedgerEvent::RequestCommitted(commit.clone()),
    ]);
    assert_eq!(state.lookup(&bot("k1"), &id("r1"), at(101)), Some(&commit));
}

/// A late receipt names the use it belongs to by this number, so a later use has a greater one,
/// before 1970 too.
#[test]
fn a_later_use_of_an_id_has_a_greater_number_on_both_sides_of_the_epoch() {
    let numbers: Vec<u64> = [-1_000_000_000, -1_000_000, 0, 1_000_000, 1_000_000_000]
        .map(|second| spent("k1", "capture", second).request.key.generation)
        .into();
    assert!(
        numbers.windows(2).all(|pair| pair[0] < pair[1]),
        "{numbers:?}"
    );
}

/// **The parts of one id are held together, and the whole write replaces them.** The literal is
/// pinned because a snapshot stores it.
#[test]
fn the_parts_of_one_id_are_held_together_and_a_whole_write_replaces_them() {
    let part = |name: &str, second| Commit {
        landed: crate::request::left_in_parts(name, "there"),
        ..spent("k1", "update_fact", second)
    };
    let mut state = after(&[
        LedgerEvent::RequestCommitted(part("claim", 100)),
        LedgerEvent::RequestCommitted(part("archive", 101)),
    ]);
    let landed = |state: &State| {
        state
            .lookup(&bot("k1"), &id("r1"), at(102))
            .expect("still kept")
            .landed
            .clone()
    };
    assert_eq!(landed(&state), "in-parts\nclaim\tthere\narchive\tthere");
    assert_eq!(
        crate::request::parts_left(&landed(&state)),
        Some(vec![("claim", "there"), ("archive", "there")])
    );

    state.apply(&LedgerEvent::RequestCommitted(spent(
        "k1",
        "update_fact",
        102,
    )));
    assert_eq!(landed(&state), "update_fact landed");
    assert_eq!(crate::request::parts_left(&landed(&state)), None);
}
