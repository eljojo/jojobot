//! **Mail as an event family on the one log.** A box, a message, a transition and a push
//! are events; [`State`] is what they say. Pure: no store, no envelope, no writer, no
//! clock. The `prepare_*` commands (added beside this) decide, from a State, which events a
//! call appends; the interpreter does not re-admit them.
//!
//! **Agreement.** Applying a prepared batch to a State gives the State that replaying the
//! same events from the same prefix gives, because both run [`State::apply`].

mod events;
mod handle;
mod handles;
mod prepare;
mod reads;
mod state;

pub use events::{
    BoxId, Cause, Imported, ImportedState, ImportedStep, MailEvent, Posted, PushEnd, PushOutcome,
    RawCell, Sender, To, Transition, Unreadable,
};
pub use handle::{Letter, Mail, Processing, PushStart, render_messages};
pub use handles::{Handles, Party};
pub use prepare::{
    Due, NotClosed, Post, Posting, Prepared, mailbox_view, message_view, prepare_create,
    prepare_finish_post, prepare_post, prepare_process, prepare_push_result, prepare_push_start,
    prepare_quarantine, prepare_read_box, prepare_read_message, prepare_repoint,
    refuse_if_set_aside,
};
pub use reads::{
    list_mailboxes, message_by_id, message_history, messages_by_id, scan_messages, select_messages,
    sent_by, sent_listing, states_by_id,
};
pub use state::{ApplyError, Counts, PushRow, SetAside, State, Step};

#[cfg(any(test, feature = "testing"))]
pub use prepare::testing;

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod agreement_tests;
#[cfg(test)]
mod prepare_tests;
#[cfg(test)]
mod reads_tests;
#[cfg(test)]
mod tests;
