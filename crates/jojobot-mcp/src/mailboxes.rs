//! **Mailboxes** — the async rail between sessions: named boxes where one
//! session leaves a message another will find.
//!
//! One file per verb, each holding its arguments, its description and an
//! entrypoint. [`wire`] is the response vocabulary and [`declined`] the
//! refusals; the machinery with a single caller lives with that caller.

use crate::answer::routes::Router as ToolRouter;

use jojobot_domain::actor::Actor;
use jojobot_domain::log::mail::{Decided, Post};
use rmcp::{ErrorData as McpError, handler::server::wrapper::Parameters, schemars, tool};

use crate::*;

#[cfg(test)]
mod closing_tests;
pub mod declined;
pub mod list_sent;
pub mod mark_processed;
#[cfg(test)]
mod operator_boxes_tests;
#[cfg(test)]
mod poll_gate_tests;
pub mod post_message;
pub mod private;
pub mod quote;
#[cfg(test)]
mod quote_tests;
pub mod read_mailbox;
pub mod read_message;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
pub mod testing;
mod visibility;
#[cfg(test)]
mod visibility_tests;
pub mod wire;

pub use list_sent::ListSentArgs;
pub use mark_processed::MarkProcessedArgs;
pub use post_message::PostMessageArgs;
pub use read_mailbox::ReadMailboxArgs;
pub use read_message::ReadMessageArgs;

pub(crate) use declined::*;
pub(crate) use wire::*;

/// This context's half of the surface — one router per verb file, summed.
pub(crate) fn router() -> ToolRouter<Jojobot> {
    Jojobot::list_sent_router()
        + Jojobot::mark_processed_router()
        + Jojobot::post_message_router()
        + Jojobot::read_mailbox_router()
        + Jojobot::read_message_router()
}

impl Jojobot {
    /// Decide an act on mail and save it, in the run of `caller`.
    async fn on_mail<T: Send + 'static>(
        &self,
        caller: &Caller,
        act: impl Fn(Post<'_>, jiff::Timestamp) -> Decided<T> + Send + 'static,
    ) -> Result<T, MailboxError> {
        let (by, run) = (
            Actor::Bot(caller.bot.clone()),
            caller.sid.as_str().to_string(),
        );
        self.writes.mail(by, Some(run), act).await
    }
}
