use super::super::tests::{archived, body, claim, created, moment, object, stamped, write};
use super::super::{ClaimEvent, ObjectBody, State};
use crate::memory::{capacity, review};

fn state_at(events: Vec<(Option<&str>, ClaimEvent)>) -> State {
    let mut state = State::default();
    for (at, event) in events {
        state.apply(&stamped(at.map(moment), None, event));
    }
    state
}

fn made(name: &str) -> ClaimEvent {
    ClaimEvent::ObjectCreated {
        object: object(name),
        body: ObjectBody {
            ..body("work", name)
        },
    }
}

/// **The newest change is the newest moment among the row and every claim write
/// of any status**, a skipped claim is left out, and a thing whose writes carry
/// no moment has none.
#[test]
fn the_newest_change_is_the_newest_moment_of_any_write_that_counts() {
    let state = state_at(vec![
        (Some("2026-04-01T00:00:00Z"), made("work:alpha")),
        (
            Some("2026-04-02T00:00:00Z"),
            created("r1", claim("f1", "work:alpha", "a", 3)),
        ),
        (
            Some("2026-04-09T00:00:00Z"),
            created("r2", claim("f2", "work:alpha", "ledger", 3)),
        ),
        (
            Some("2026-04-09T00:00:00Z"),
            write(
                "r2",
                "work:alpha",
                capacity::ENGINE_RECORD,
                1,
                capacity::RELEASE_NOTES_RECORD,
            ),
        ),
        (
            Some("2026-04-05T00:00:00Z"),
            archived("r1", "f1", "work:alpha"),
        ),
        (None, made("work:beta")),
        (Some("2026-04-01T00:00:00Z"), made("work:delta")),
        (
            Some("2026-04-02T00:00:00Z"),
            created("r4", claim("f1", "work:delta", "d", 3)),
        ),
        (
            Some("2026-04-12T00:00:00Z"),
            write("r4", "work:delta", review::DEFRAGGED_AT, 1, "x"),
        ),
        (Some("2026-04-01T00:00:00Z"), made("work:gamma")),
        (
            Some("2026-04-02T00:00:00Z"),
            created("r3", claim("f1", "work:gamma", "g", 3)),
        ),
        (
            Some("2026-04-07T00:00:00Z"),
            ClaimEvent::ObjectRevised {
                object: object("work:gamma"),
                body: ObjectBody {
                    archived: true,
                    ..body("work", "work:gamma")
                },
            },
        ),
    ]);
    assert_eq!(
        state.newest_change(&object("work:gamma")),
        Some(moment("2026-04-07T00:00:00Z")),
        "the row of the thing counts too"
    );
    assert_eq!(
        state.newest_change(&object("work:alpha")),
        Some(moment("2026-04-05T00:00:00Z")),
        "a taken-back claim still counts; the claim that carries the ledger of \
         release notes, and its writes, do not"
    );
    assert_eq!(
        state.newest_change(&object("work:delta")),
        Some(moment("2026-04-02T00:00:00Z")),
        "a bookkeeping key is no change of the thing"
    );
    assert_eq!(state.newest_change(&object("work:beta")), None);
}
