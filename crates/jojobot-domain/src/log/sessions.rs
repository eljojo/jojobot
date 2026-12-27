//! Sessions as a pure event family. Prepare decides; apply interprets decided values.
//! Projection and ledger membership belong to integration, not this family module.

mod board;
mod events;
mod handle;
mod imported;
mod prepare;
mod reads;
mod state;
#[cfg(any(test, feature = "testing", feature = "room-harness"))]
mod testing;

pub use board::*;
pub use events::*;
pub use handle::*;
pub use imported::*;
pub use prepare::*;
pub use reads::*;
pub use state::{ApplyError, State};
#[cfg(any(test, feature = "testing", feature = "room-harness"))]
pub use testing::*;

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

#[cfg(test)]
mod agreement_tests;
#[cfg(test)]
mod check_tests;
#[cfg(test)]
mod prepare_tests;
#[cfg(test)]
mod rekey_tests;
#[cfg(test)]
mod tests;
