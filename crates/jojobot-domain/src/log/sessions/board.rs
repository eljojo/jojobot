//! What a boot finds on a bot's board, decided over the State the log holds.

use jiff::{Timestamp, civil::Date};

use super::{Prepared, Run, State, prepare_close, summaries_of};
use crate::log::{ObjectId, RunId};
use crate::session::{SessionError, SessionState};

/// **What a boot found on this bot's board**, after the sweep has been decided.
#[derive(Debug, Default)]
pub struct Board {
    /// Every run still working, all of them: a bot may have several at once.
    pub live: Vec<Run>,
    /// The one stopped run worth bringing up, if there is one.
    pub offerable: Option<Run>,
    /// **The newest run that was wrapped up.** Not a resume candidate: it is the handover.
    pub handover: Option<Run>,
    /// The runs the sweep closes.
    pub swept: Vec<RunId>,
    /// Every run of the bot that carries a wrap window, as the read saw it.
    pub windows_open: Vec<RunId>,
}

impl Board {
    /// What is on a bot's board, given its runs newest first and the ones swept. Pure, so a
    /// boot that sweeps and a read that does not decide on one definition.
    pub fn of(existing: Vec<Run>, swept: Vec<RunId>, now: Timestamp, today: Option<Date>) -> Board {
        let live: Vec<Run> = existing
            .iter()
            .filter(|run| run.state == SessionState::Active && !run.is_stale(now, today))
            .cloned()
            .collect();
        let handover = existing
            .iter()
            .filter(|run| run.state == SessionState::Wrapped)
            .max_by_key(|run| run.wrapped_at())
            .cloned();
        let windows_open = existing
            .iter()
            .filter(|run| run.window != super::Window::Closed)
            .map(|run| run.run.clone())
            .collect();
        // **The run this boot just marked abandoned is the archetypal "resume last
        // session"**, so it is a candidate here although the list still says active.
        let offerable = existing
            .into_iter()
            .map(|run| match swept.contains(&run.run) {
                true => Run {
                    state: SessionState::Abandoned,
                    ..run
                },
                false => run,
            })
            .find(|run| run.is_offerable(now, today));
        Board {
            live,
            offerable,
            handover,
            swept,
            windows_open,
        }
    }
}

fn runs_of(state: &State, bot: &ObjectId) -> Result<Vec<Run>, SessionError> {
    summaries_of(state, bot)?
        .into_iter()
        .map(|summary| super::session(state, &summary.run))
        .collect()
}

/// **The board as a boot finds it, with the sweep decided**: the events that close each
/// stale run and the board as it reads afterwards.
pub fn sweep_and_find(
    state: &State,
    bot: &ObjectId,
    now: Timestamp,
    today: Option<Date>,
) -> Result<Prepared<Board>, SessionError> {
    let existing = runs_of(state, bot)?;
    let mut events = Vec::new();
    let mut swept = Vec::new();
    for stale in existing.iter().filter(|run| run.is_stale(now, today)) {
        events.extend(prepare_close(state, &stale.run, SessionState::Abandoned, None, now)?.events);
        swept.push(stale.run.clone());
    }
    Ok(Prepared {
        events,
        answer: Board::of(existing, swept, now, today),
    })
}

/// **The board as a boot would find it, with nothing written**: every run a sweep would
/// close reads as already closed.
pub fn find_without_sweeping(
    state: &State,
    bot: &ObjectId,
    now: Timestamp,
    today: Option<Date>,
) -> Result<Board, SessionError> {
    let existing = runs_of(state, bot)?;
    let would_sweep = existing
        .iter()
        .filter(|run| run.is_stale(now, today))
        .map(|run| run.run.clone())
        .collect();
    Ok(Board::of(existing, would_sweep, now, today))
}

#[cfg(test)]
mod tests;
