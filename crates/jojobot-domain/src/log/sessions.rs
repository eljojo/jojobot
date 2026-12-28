//! **Runs**: the events the log keeps of them, and what those events come to. What a call may do
//! to a run is decided in its turn (`log/claims/turn`).

mod events;
mod imported;
mod run;
mod state;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use events::*;
pub use imported::*;
pub use run::{Entry, Run};
pub use state::{ApplyError, Board, Calls, State};

impl From<crate::log::LogError> for crate::session::SessionError {
    fn from(error: crate::log::LogError) -> Self {
        use crate::log::LogError;
        match error {
            LogError::Indeterminate => Self::Indeterminate,
            LogError::Conflict => Self::Conflict,
            LogError::Refused(reason) => Self::Refused(reason),
            other => Self::Store(other.to_string()),
        }
    }
}
