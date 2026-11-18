//! **What a mail event says.** Each variant is a complete decided value: every guard ran
//! in prepare, so the interpreter ([`super::State::apply`]) only keeps what the event
//! says. The payload enum is its own wire form: serde writes the variant name, and
//! [`MailEvent::kind`] gives the same name as the event kind under the family prefix.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::mailbox::{MailboxName, MessageId, MessageState, TakenBy};
use crate::memory::EntityId;

/// **A box's permanent identity.** A message holds it, so a rename or a new owner
/// rewrites no message.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BoxId(pub String);

/// One fact about mail, complete when written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MailEvent {
    /// A box opened for its owner.
    MailboxCreated {
        box_id: BoxId,
        name: MailboxName,
        owner: EntityId,
    },
    /// A box moved to another owner and name; its messages stay in it.
    MailboxRepointed {
        box_id: BoxId,
        from_owner: EntityId,
        to_owner: EntityId,
        name_after: MailboxName,
    },
    /// A message was left in a box.
    MessagePosted(Box<Posted>),
    /// A message moved out of `new`, or was set aside.
    MessageTransitioned(Transition),
    /// A push to a person was owed for this message from `due_at`.
    PushQueued {
        message: MessageId,
        due_at: Timestamp,
    },
    /// One attempt to send it. `next_due` is when the next attempt is owed, or none.
    PushAttempted {
        message: MessageId,
        attempt: u32,
        outcome: PushOutcome,
        at: Timestamp,
        next_due: Option<Timestamp>,
    },
    /// The push is over.
    PushFinished {
        message: MessageId,
        outcome: PushEnd,
        at: Timestamp,
    },
    /// One stored message, carried whole from the old rows.
    MessageImported(Box<Imported>),
    /// Every stored message has been imported; mail verbs may write.
    MailImportCompleted,
}

impl MailEvent {
    /// The event kind: the variant name, the same spelling serde writes.
    pub fn kind(&self) -> &'static str {
        match self {
            MailEvent::MailboxCreated { .. } => "MailboxCreated",
            MailEvent::MailboxRepointed { .. } => "MailboxRepointed",
            MailEvent::MessagePosted(_) => "MessagePosted",
            MailEvent::MessageTransitioned(_) => "MessageTransitioned",
            MailEvent::PushQueued { .. } => "PushQueued",
            MailEvent::PushAttempted { .. } => "PushAttempted",
            MailEvent::PushFinished { .. } => "PushFinished",
            MailEvent::MessageImported(_) => "MessageImported",
            MailEvent::MailImportCompleted => "MailImportCompleted",
        }
    }
}

/// What a post decided. The body is the stored text, mentions resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posted {
    pub message: MessageId,
    pub box_id: BoxId,
    pub sender: String,
    pub recipient: EntityId,
    pub subject: Option<String>,
    pub body: String,
    pub in_reply_to: Option<MessageId>,
    /// The first message of the exchange this one answers, or itself.
    pub thread_root: MessageId,
    pub supersedes: Option<MessageId>,
    pub sent_at: Timestamp,
    pub sender_mail_waiting_at_send: Option<usize>,
    pub posted_by_session: Option<String>,
}

/// Which act made a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// The caller named this message.
    Explicit,
    /// A reply into the poster's own box closed it.
    ClosedByReply,
    /// A newer message of the same sender on the thread closed it.
    ClosedByThread,
}

/// Where a message goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum To {
    Read,
    Processed,
    Quarantined,
}

/// One change of a message's state, with every value it carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub message: MessageId,
    /// The stored state it leaves: `new`, `read` or `processed`.
    pub from: MessageState,
    pub to: To,
    /// The box of the caller that made it, when a box made it.
    pub by_box: Option<BoxId>,
    /// How the message left `new`; set on a transition to `read` only.
    pub taker: Option<TakenBy>,
    pub notes: Option<String>,
    /// Why it was set aside; set on a transition to `quarantined` only.
    pub reason: Option<String>,
    pub at: Timestamp,
    pub cause: Cause,
}

/// What came of one push attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushOutcome {
    Sent,
    Refused,
    Failed,
}

/// How a push ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushEnd {
    Sent,
    Abandoned,
    /// The message was set aside or processed before the push went out.
    Withdrawn,
}

/// The state a stored message was in when it was imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportedState {
    New,
    Read,
    Processed,
    /// Set aside on purpose, with who did it and why.
    Quarantined {
        by: String,
        reason: String,
    },
}

/// One step of a stored message's own history, in stored order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedStep {
    pub to: To,
    pub notes: Option<String>,
    pub session: Option<String>,
    pub at: Timestamp,
}

/// A stored message, whole: its row and its history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub posted: Posted,
    pub state: ImportedState,
    pub taken_by: Option<TakenBy>,
    pub notes: Option<String>,
    pub history: Vec<ImportedStep>,
}
