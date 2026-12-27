//! **An act on mail, in the change it is part of.** It is decided over the things as this change
//! has them, and saved with it.

use super::*;
use crate::log::command::Prepared;
use crate::log::mail::{MailEvent, Post, Posting};
use crate::mailbox::{MailboxError, MessageId, NewMessage};

impl Turn<'_> {
    pub fn mail<T>(
        &mut self,
        act: impl FnOnce(Post<'_>, Timestamp) -> Result<Prepared<MailEvent, T>, MailboxError>,
    ) -> Result<T, MailboxError> {
        let Prepared { events, answer } = act(
            Post {
                mail: self.before.mail,
                claims: &self.now,
            },
            self.at,
        )?;
        let filed: Vec<_> = events
            .into_iter()
            .map(|event| Member::Mail(self.said(event)))
            .collect();
        self.change.beside.extend(filed);
        Ok(answer)
    }

    /// Leave a message. A sender that `delivers` is handed its own waiting mail with it.
    pub fn post(&mut self, new: &NewMessage, delivers: bool) -> Result<Posting, MailboxError> {
        let id = MessageId(crate::handle::draw(16));
        // Pushes and their retries go by the real clock, also on a server set to another day.
        let pushed = self.pushes.then(jiff::Timestamp::now);
        self.mail(|post, at| post.post(id, new, at, pushed, delivers))
    }
}
