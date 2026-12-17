//! What a boot finds on a bot's board, decided over the State the log holds.

use jiff::{Timestamp, civil::Date};

use super::{Run, State, summaries_of};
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
    /// The names of the runs stored active that read as abandoned: quiet past the limit, never
    /// closed.
    pub abandoned: Vec<String>,
    /// Every run of the bot that carries a wrap window, as the read saw it.
    pub windows_open: Vec<RunId>,
}

impl Board {
    /// What is on a bot's board, given its runs newest first. A run's abandonment is judged
    /// from its last beat here and written nowhere.
    pub fn of(existing: Vec<Run>, now: Timestamp, today: Option<Date>) -> Board {
        let abandoned: Vec<String> = existing
            .iter()
            .filter(|run| run.is_stale(now, today))
            .map(|run| run.sid.clone().unwrap_or_else(|| run.id.0.clone()))
            .collect();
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
        // **A run that went quiet is the archetypal "resume last session"**, so it is a
        // candidate here although its record still says active.
        let offerable = existing
            .into_iter()
            .map(|run| match run.is_stale(now, today) {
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
            abandoned,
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

/// **The board of a bot as a boot finds it**, decided over the State and written nowhere:
/// every run quiet past the limit reads as abandoned.
pub fn find(
    state: &State,
    bot: &ObjectId,
    now: Timestamp,
    today: Option<Date>,
) -> Result<Board, SessionError> {
    Ok(Board::of(runs_of(state, bot)?, now, today))
}

#[cfg(test)]
mod tests;
