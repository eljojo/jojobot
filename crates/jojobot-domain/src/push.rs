//! Pushes — a message that lands in a person's box reaches their phone.
//!
//! A **bounded context beside Mailboxes**, in a table of its own: the mail rail
//! stores messages and this stores the intent to tell somebody about one. The two
//! share exactly one thing, a [`MessageId`].
//!
//! Three rules shape the whole context:
//!
//! * **The intent is written with the message.** A store that accepts a post to a
//!   person's box also writes one row here, in the same transaction, so a restart
//!   between the two loses nothing and a crash cannot leave a message with no
//!   intent beside it.
//! * **Delivery never touches the post.** Posting writes a row and returns. The
//!   row is drained afterwards, by whoever nudges: a failed delivery is a row
//!   that stays, and posting never waits on it or fails because of it.
//! * **A push is retried for a bounded window and then given up on, aloud.** There
//!   is no poller. A row is looked at when a post arrives or when its own retry
//!   falls due, and a row older than the window is abandoned and named.
//!
//! The row holds no text. What is pushed is read from the message when it is sent,
//! through the same port every other reader uses, so a handle written into a body
//! reads as the handle it answers to now.
//!
//! **This is user-agnostic software: no user PII, fixtures included.**

use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;

use crate::mailbox::{Message, MessageId};

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// **One push waiting to go out.** The row the outbox keeps for a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    /// The message this tells somebody about.
    pub message: MessageId,
    /// When the intent was written. The window is counted from here.
    pub enqueued_at: Timestamp,
    /// How many deliveries have failed so far.
    pub attempts: u32,
    /// The first moment this may be tried again.
    pub next_attempt_at: Timestamp,
}

/// Why the outbox could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum PushError {
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The store behind the outbox failed.
    #[error("the push outbox could not be reached: {0}")]
    Store(String),
}

/// **The durable list of pushes not yet delivered.**
///
/// Written by the mailbox store itself, in the transaction that accepts the post;
/// this port is only the reading side and the three ways a row ends.
#[async_trait]
pub trait Outbox: Send + Sync {
    /// Every pending push whose `next_attempt_at` is at or before `now`, oldest
    /// first.
    async fn due(&self, now: Timestamp) -> Result<Vec<Push>, PushError>;

    /// The earliest `next_attempt_at` among the pending pushes, or `None` when
    /// nothing is pending. What a runner sleeps until.
    async fn next_due(&self) -> Result<Option<Timestamp>, PushError>;

    /// The push went out. The row stays, marked sent, and is never due again.
    async fn sent(&self, message: &MessageId, at: Timestamp) -> Result<(), PushError>;

    /// The delivery failed: this is the `attempts`-th failure, and the next try
    /// is no sooner than `next_attempt_at`.
    async fn failed(
        &self,
        message: &MessageId,
        attempts: u32,
        next_attempt_at: Timestamp,
    ) -> Result<(), PushError>;

    /// The push will not be tried again. The row stays, marked abandoned.
    async fn abandoned(&self, message: &MessageId, at: Timestamp) -> Result<(), PushError>;
}

/// **The one thing a post does about a push once its row is written**: tell
/// whoever delivers that there is something to look at. It returns at once and
/// never fails, because posting must not wait on a push or fail because of one.
pub trait Nudge: Send + Sync {
    /// Something was written to the outbox; look at it.
    fn nudge(&self);
}

/// **What is sent**, composed from a message and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// The subject, or the sender's handle when the message has none.
    pub title: String,
    /// The sender on the first line, a blank line, then the body.
    pub body: String,
}

impl Notification {
    /// The notification a message becomes.
    pub fn of(message: &Message) -> Self {
        let sender = message.sender.trim();
        let title = match message.subject.as_deref().map(str::trim) {
            Some(subject) if !subject.is_empty() => subject.to_string(),
            _ => sender.to_string(),
        };
        Notification {
            title,
            body: format!("From {sender}\n\n{}", message.body),
        }
    }
}

/// Why a delivery did not go out.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Undelivered(pub String);

/// **The service that carries a notification to the phone.** One method, so the
/// service is a detail of an adapter and the policy below never names it.
#[async_trait]
pub trait Notifier: Send + Sync {
    /// Deliver one notification, or say why it did not go.
    async fn deliver(&self, notification: &Notification) -> Result<(), Undelivered>;
}

/// **How long a push is chased.** Counted from the moment the intent was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// The wait after the first failure. Each failure doubles it.
    pub first_delay: Duration,
    /// The longest a single wait grows to.
    pub longest_delay: Duration,
    /// How long after the intent was written the last try is made. A push that
    /// has not gone out by then is abandoned.
    pub window: Duration,
}

impl Policy {
    /// The wait after the `attempts`-th failure.
    pub fn delay_after(&self, attempts: u32) -> Duration {
        let doublings = attempts.saturating_sub(1).min(32);
        self.first_delay
            .saturating_mul(2u32.saturating_pow(doublings))
            .min(self.longest_delay)
    }
}

impl Default for Policy {
    /// Ten seconds, doubling to five minutes, for one hour.
    fn default() -> Self {
        Policy {
            first_delay: Duration::from_secs(10),
            longest_delay: Duration::from_secs(300),
            window: Duration::from_secs(3600),
        }
    }
}

/// **What one pass over the outbox did.**
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Drained {
    /// Pushes that went out in this pass.
    pub sent: Vec<MessageId>,
    /// Pushes given up on in this pass, each with the reason it is not coming.
    pub abandoned: Vec<(MessageId, String)>,
    /// Pushes ended without being tried, because the message no longer needs
    /// one: the sender replaced it or the operator finished it. Each carries the
    /// reason. Nothing was lost, so this is not an abandonment.
    pub withdrawn: Vec<(MessageId, String)>,
    /// Pushes whose outcome the outbox could not record, each with the store's
    /// error. The row stays due, so the next pass tries the push again.
    pub unrecorded: Vec<(MessageId, String)>,
    /// The earliest moment a pending push is next due, or `None` when nothing
    /// is pending. A runner that sleeps until this moment never polls.
    pub next_due: Option<Timestamp>,
}

/// **The policy of delivering pushes**, over the ports it needs.
pub struct Pushing<'a> {
    pub mail: &'a crate::log::mail::Mail,
    pub notifier: &'a dyn Notifier,
    pub policy: Policy,
}

impl Pushing<'_> {
    pub async fn drain(&self, now: Timestamp) -> Result<Drained, PushError> {
        let mut drained = Drained::default();
        for id in self.mail.due_pushes(now).map_err(mail_error)? {
            if let Err(error) = self.settle(&id, now, &mut drained).await {
                drained.unrecorded.push((id, error.to_string()));
            }
        }
        drained.next_due = self.mail.next_push_due().map_err(mail_error)?;
        Ok(drained)
    }

    async fn settle(
        &self,
        id: &MessageId,
        now: Timestamp,
        drained: &mut Drained,
    ) -> Result<(), PushError> {
        use crate::log::mail::{PushEnd, PushStart};
        match self
            .mail
            .push_start(id, now, &self.policy)
            .await
            .map_err(mail_error)?
        {
            None => {}
            Some(PushStart::Over(PushEnd::Abandoned)) => {
                drained
                    .abandoned
                    .push((id.clone(), "the retry window elapsed".into()));
            }
            Some(PushStart::Over(_)) => {
                drained
                    .withdrawn
                    .push((id.clone(), "the message no longer needs a push".into()));
            }
            Some(PushStart::Send(message)) => {
                let sent = self.notifier.deliver(&Notification::of(&message)).await;
                let next = self
                    .mail
                    .push_result(id, sent.is_ok(), now, &self.policy)
                    .await
                    .map_err(mail_error)?;
                match sent {
                    Ok(()) => drained.sent.push(id.clone()),
                    Err(error) if next.is_none() => {
                        drained.abandoned.push((id.clone(), error.to_string()))
                    }
                    Err(_) => {}
                }
            }
        }
        Ok(())
    }
}

fn mail_error(error: crate::mailbox::MailboxError) -> PushError {
    match error {
        crate::mailbox::MailboxError::Indeterminate => PushError::Indeterminate,
        other => PushError::Store(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_doubles_and_is_capped() {
        let policy = Policy {
            first_delay: Duration::from_secs(10),
            longest_delay: Duration::from_secs(40),
            window: Duration::from_secs(100),
        };
        let waits: Vec<u64> = (1..=6).map(|n| policy.delay_after(n).as_secs()).collect();
        assert_eq!(waits, vec![10, 20, 40, 40, 40, 40]);
    }
}
