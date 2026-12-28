//! **What happened to mail.** A message names who it is for and who sent it by the ids that do not
//! move, so no rename touches it.

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::log::ObjectId;
use crate::mailbox::{MessageId, MessageState, TakenBy};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum MailEvent {
    MessagePosted(Box<Posted>),
    /// A message left `new`, was finished or was set aside.
    MessageTransitioned(Transition),
    /// A push to a person is owed for this message from `due_at`.
    PushQueued {
        message: MessageId,
        due_at: Timestamp,
    },
    /// One attempt to send it. `next_due` is when the next one is owed, or none.
    PushAttempted {
        message: MessageId,
        attempt: u32,
        outcome: PushOutcome,
        at: Timestamp,
        next_due: Option<Timestamp>,
    },
    PushFinished {
        message: MessageId,
        outcome: PushEnd,
        at: Timestamp,
    },

    // What a log from before this build holds, and nothing writes any more.
    /// A box was a thing of its own, and its messages went with it to another owner.
    MailboxCreated {
        box_id: String,
        owner: ObjectId,
    },
    MailboxRepointed {
        from_owner: ObjectId,
        to_owner: ObjectId,
    },
    /// One message, carried whole from the rows before the log.
    MessageImported(Box<Imported>),
    /// A row that could not be read as a message, kept whole and counted.
    UnreadableImported(Box<Unreadable>),
    MailImportCompleted,
}

impl MailEvent {
    /// The variant's name, as serde writes it.
    pub fn kind(&self) -> &'static str {
        match self {
            MailEvent::MessagePosted(_) => "MessagePosted",
            MailEvent::MessageTransitioned(_) => "MessageTransitioned",
            MailEvent::PushQueued { .. } => "PushQueued",
            MailEvent::PushAttempted { .. } => "PushAttempted",
            MailEvent::PushFinished { .. } => "PushFinished",
            MailEvent::MailboxCreated { .. } => "MailboxCreated",
            MailEvent::MailboxRepointed { .. } => "MailboxRepointed",
            MailEvent::MessageImported(_) => "MessageImported",
            MailEvent::UnreadableImported(_) => "UnreadableImported",
            MailEvent::MailImportCompleted => "MailImportCompleted",
        }
    }
}

/// Who sent a message. jojobot itself can, and has no mail of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Sender {
    Object(ObjectId),
    App(crate::app::AppId),
    Jojobot,
}

/// A message as it was left. The text is the stored one, its mentions resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Posted {
    pub message: MessageId,
    pub sender: Sender,
    pub recipient: ObjectId,
    pub subject: Option<String>,
    pub body: String,
    pub in_reply_to: Option<MessageId>,
    /// The first message of the exchange this one is in, or itself.
    pub thread_root: MessageId,
    pub supersedes: Option<MessageId>,
    pub sent_at: Timestamp,
    pub sender_mail_waiting_at_send: Option<usize>,
    pub posted_by_session: Option<String>,
}

/// Where a message goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum To {
    Read,
    Processed,
    Quarantined,
}

/// One change of a message's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Transition {
    pub message: MessageId,
    pub from: MessageState,
    pub to: To,
    /// How it left `new`; with a change to `read` only.
    pub taker: Option<TakenBy>,
    pub notes: Option<String>,
    /// Why it was set aside; with a change to `quarantined` only.
    pub reason: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PushOutcome {
    Sent,
    Refused,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PushEnd {
    Sent,
    Abandoned,
    /// The message was finished, replaced or set aside before the push went out.
    Withdrawn,
}

// ── from before the log ─────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ImportedState {
    New,
    Read,
    Processed,
    Quarantined {
        by: String,
        reason: String,
        at: Option<Timestamp>,
    },
}

/// One change in the history of a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    /// The number an old log stored for this change. A change with none counts on from the one
    /// before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<u32>,
    pub from: Option<MessageState>,
    pub to: To,
    pub notes: Option<String>,
    pub reason: Option<String>,
    pub session: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Imported {
    pub posted: Posted,
    pub state: ImportedState,
    pub taken_by: Option<TakenBy>,
    pub notes: Option<String>,
    pub history: Vec<Step>,
}

/// One cell of a stored row: `None` is a null, which is not an empty text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RawCell {
    pub column: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unreadable {
    pub card: MessageId,
    pub box_id: Option<String>,
    pub raw: Vec<RawCell>,
    pub why: String,
}
