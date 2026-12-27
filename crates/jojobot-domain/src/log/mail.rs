//! **Mail: what is left for one who is not here.** A message names who it is for, and a box is
//! the mail of its owner and nothing more. So none is opened, named, moved or missing.

mod acts;
mod events;
mod state;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use acts::{Decided, Due, NotClosed, Post, Posting};
pub use events::{
    Imported, ImportedState, MailEvent, Posted, PushEnd, PushOutcome, RawCell, Sender, Step, To,
    Transition, Unreadable,
};
pub use state::{ApplyError, Letter, Push, State};
