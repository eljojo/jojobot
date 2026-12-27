//! Mail: leave a message for one who is not here, and see what is new, what was seen and what is
//! handled.
//!
//! Beside Memory, not a part of it: a message is no entity and no fact. It goes from `new` to
//! `read` to `processed`, which is final; nothing is ever deleted.
//!
//! **Delivery is not consumption.** A read hands over all that is unprocessed and moves the new
//! ones to `read`. The reader marks a message processed only after acting on it, so a crash leaves
//! it there as seen before. **The one exception is a message its sender replaced before anybody
//! took it**: it stays `new`, is not delivered, and the counts name it apart.
//!
//! **This is user-agnostic software: no user PII, fixtures included.** Mailbox
//! names and senders in tests and examples are openly fictional or generic.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::memory::{EntityId, MemoryError};
use crate::text;

pub mod quote;
pub mod visibility;

/// **The name an answer gives to somebody's mail**: a bot's bare slug, and a person's with the
/// word of the kind before it, so the two can never be the same.
pub fn box_name(owner: &EntityId) -> String {
    match owner.kind() == Some(crate::memory::EntityKind::PERSON) {
        true => format!("person-{}", owner.slug()),
        false => owner.slug().to_string(),
    }
}

/// A message's id — drawn by `Mail` as a 16-character handle. Validated as a
/// narrow token here so an id arriving from a client can never carry a path
/// segment, a quote, or a newline into a URL or a card.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct MessageId(pub String);

impl MessageId {
    /// Borrow the underlying id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for MessageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a message sits in its box. **The column is the state** — there is no
/// separate status field to disagree with it, exactly as a fact's home doc, not
/// a subject cell, decides whose page it is on.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum MessageState {
    /// Left, never delivered.
    New,
    /// Delivered to a consumer, not yet acted on.
    Read,
    /// Acted on. Terminal — archive, never deletion.
    Processed,
    /// **Replaced by a later message from the same sender before anybody took
    /// it** (rule 763). Final, like [`MessageState::Processed`]: it is never
    /// delivered, never counted as waiting and never listed with the mail that
    /// is. **It is read off the replacement, not stored**: a message is
    /// superseded exactly while a replacement that has not been set aside names
    /// it and it is still `new`, so setting the replacement aside gives the
    /// original back, and no stored row has to move at an upgrade. Never a
    /// column and never in [`MessageState::ALL`].
    Superseded,
}

impl MessageState {
    /// Every STORED state, in funnel order — which is also the column order on
    /// the board. What reads a board's columns walks this, so a column title that is
    /// no state is never mistaken for one; **an adapter names its own columns**
    /// rather than deriving them here, because the board is that adapter's to
    /// provision and this is the domain. [`MessageState::Superseded`] is read
    /// off a replacement and is not among them.
    pub const ALL: [MessageState; 3] = [
        MessageState::New,
        MessageState::Read,
        MessageState::Processed,
    ];

    /// The wire token — and the column's title on the board.
    pub fn as_token(self) -> &'static str {
        match self {
            MessageState::New => "new",
            MessageState::Read => "read",
            MessageState::Processed => "processed",
            MessageState::Superseded => "superseded",
        }
    }

    /// Parse a state token. Strict: a column title jojobot doesn't recognize is
    /// not a state, and guessing one would file a message in a lifecycle stage
    /// nobody chose.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_token() == token.trim())
    }

    /// Whether this state means "still owed work" — the set `read_mailbox`
    /// delivers. `processed` and `superseded` are final, so they are the states
    /// that aren't.
    pub fn is_unprocessed(self) -> bool {
        !matches!(self, MessageState::Processed | MessageState::Superseded)
    }

    /// **The state a stored message is served in**: a `new` message that a
    /// replacement names is `superseded`, whatever else it is. The one rule every
    /// store applies where it builds a [`Message`], so the real store and the
    /// double answer alike (rule 498).
    pub fn served(stored: MessageState, superseded_by: Option<&MessageId>) -> MessageState {
        match (stored, superseded_by) {
            (MessageState::New, Some(_)) => MessageState::Superseded,
            (stored, _) => stored,
        }
    }
}

/// **The state token a deliberate quarantine writes into the column
/// `MessageState` reads.** Deliberately never one of [`MessageState::ALL`]:
/// [`MessageState::from_token`] answers `None` for it, on any build, so a
/// binary that predates this reads the row exactly as it already reads any
/// other token it does not recognize — unreadable, never crashed, never
/// served. That absence is the whole upgrade story; nothing else makes it
/// true.
pub const QUARANTINE_STATE_TOKEN: &str = "quarantined";

impl std::fmt::Display for MessageState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_token())
    }
}

/// The slug charset: `[a-z0-9-]`. Deliberately narrow — no newline (forge a line
/// in a machine block), no backtick (close a fence), no space, no uppercase (so
/// a name has exactly one spelling).
fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// **The one check before a message is set aside.** A processed message is
/// terminal and its archive stays readable for ever, and no verb lifts a
/// quarantine, so quarantining one would make a finished record unreadable for
/// good. Every store calls this after it has found the message and judged the
/// box, so the real store and the double answer alike (rule 498).
pub fn refuse_quarantine_of(id: &MessageId, state: MessageState) -> Result<(), MailboxError> {
    match state {
        MessageState::Processed => Err(MailboxError::AlreadyProcessed {
            attempted: id.to_string(),
        }),
        MessageState::Superseded => Err(MailboxError::AlreadySuperseded {
            attempted: id.to_string(),
        }),
        MessageState::New | MessageState::Read => Ok(()),
    }
}

/// Validate a message id arriving from a client. Same narrow token as a mailbox
/// name: an id is used to select a card to rewrite, so it never carries free
/// text.
///
/// **Length is checked apart from the charset**, for the same reason
/// [`validate_mailbox_name`] does: a caller past the cap gets told the cap and
/// the length it sent, not the charset rule alone.
pub fn validate_message_id(id: &MessageId) -> Result<(), MailboxError> {
    let i = id.as_str();
    if i.chars().count() > 64 {
        return Err(MailboxError::InvalidMessage(format!(
            "a message id may be 64 characters and this one is {}",
            i.chars().count()
        )));
    }
    let ok = !i.is_empty() && i.bytes().all(is_slug_byte);
    if ok {
        Ok(())
    } else {
        Err(MailboxError::InvalidMessageId(i.to_string()))
    }
}

/// A line break, either byte — refused as hard in a machine-block field as the
/// Memory codec refuses it in a table cell, and for the same reason: a field is
/// one line inside a fenced block, so a newline forges a second field.
fn breaks_the_line(value: &str) -> bool {
    value.contains('\n') || value.contains('\r')
}

/// Validate a caller-declared sender. **Provenance is required on every
/// message** — a message with no attributable origin is one nobody can reply to
/// or hold to account — so it is non-empty, and one plain line because it rides
/// in the machine block *and* in the card's title.
pub fn validate_sender(sender: &str) -> Result<(), MailboxError> {
    let s = sender.trim();
    if s.is_empty() {
        return Err(MailboxError::InvalidMessage("sender is empty".into()));
    }
    if s.chars().count() > 120 {
        return Err(MailboxError::InvalidMessage(format!(
            "a sender may be 120 characters and this one is {}",
            s.chars().count()
        )));
    }
    if breaks_the_line(s) || s.contains('`') || s.chars().any(char::is_control) {
        return Err(MailboxError::InvalidMessage(
            "sender must be one plain line (no newline, no backtick)".into(),
        ));
    }
    Ok(())
}

/// Validate a message body. Multi-line is the ordinary case here — a message is
/// prose, not a table cell — so only emptiness is refused.
pub fn validate_body(body: &str) -> Result<(), MailboxError> {
    if body.trim().is_empty() {
        return Err(MailboxError::InvalidMessage("body is empty".into()));
    }
    Ok(())
}

/// Validate a message's subject — the one-line title a poster gives it.
///
/// **Optional, and blank is absent.** The convention it replaces was "put a
/// title on the first line of the body", which nothing enforced and nothing
/// could read back: every message already had a first line, so a reader could
/// not tell a title from a sentence. A declared subject can be shown as one; a
/// message without one is ordinary, and inventing a title for it would be the
/// same guess in the other direction.
///
/// One plain line, for the reason `sender` is: it rides in the machine block
/// *and* in the card's title.
pub fn validate_subject(subject: Option<&str>) -> Result<(), MailboxError> {
    let Some(subject) = subject else {
        return Ok(());
    };
    if subject.trim().is_empty() {
        return Ok(());
    }
    if breaks_the_line(subject) || subject.contains('`') || subject.chars().any(char::is_control) {
        return Err(MailboxError::InvalidMessage(
            "subject must be one plain line (no newline, no backtick)".into(),
        ));
    }
    if subject.chars().count() > 120 {
        return Err(MailboxError::InvalidMessage(format!(
            "a subject may be 120 characters and this one is {}",
            subject.chars().count()
        )));
    }
    Ok(())
}

/// Validate the outcome notes a consumer records when it marks a message
/// processed. One plain line: notes ride in the machine block beside `sender`.
///
/// **Length is not validated here** — it is a cut, not a refusal, and
/// [`normalize_notes`] makes it. What is refused is what a one-line field
/// genuinely cannot carry: a newline, a backtick, a control character. Those
/// are shapes the caller can fix; being long is not.
pub fn validate_notes(notes: Option<&str>) -> Result<(), MailboxError> {
    let Some(notes) = notes else { return Ok(()) };
    if notes.trim().is_empty() {
        return Ok(());
    }
    if breaks_the_line(notes) || notes.contains('`') || notes.chars().any(char::is_control) {
        return Err(MailboxError::InvalidMessage(
            "notes must be one plain line (no newline, no backtick)".into(),
        ));
    }
    Ok(())
}

/// Normalize a body to the form that survives a round-trip through the store:
/// edge whitespace is not significant, and no store preserves it; CRLF line
/// endings become plain `\n`, because a store that reconstructs text
/// line-by-line strips the `\r`s — normalizing here is what keeps one contract
/// from getting two answers.
///
/// Folded to a **fixpoint**: a single non-overlapping replace turns `\r\r\n`
/// into exactly the `\r\n` it was meant to remove. A lone `\r` with no `\n`
/// after it is left alone — it is body text, and line-based stores keep it.
pub fn normalize_body(body: &str) -> String {
    let mut body = body.to_string();
    while body.contains("\r\n") {
        body = body.replace("\r\n", "\n");
    }
    body.trim().to_string()
}

/// How much of an outcome record a message card carries, in characters.
///
/// **Generous, and a cut rather than a refusal** — see [`normalize_notes`].
pub const NOTES_BUDGET: usize = text::OUTCOME_NOTES.budget;

/// Normalize optional notes — blank notes are no notes, not empty ones, and a
/// record longer than [`NOTES_BUDGET`] is **cut to fit rather than refused**.
///
/// The crash contract asks a consumer to write down what happened, including a
/// failure. A cap that rejects the whole call makes the ask and the answer
/// contradict each other: the message stays unprocessed, so the cap costs
/// exactly the record it is policing. That is why this is a cut.
///
/// The cut **says so** with a trailing ellipsis, because notes that quietly
/// stop mid-sentence read as a consumer who trailed off rather than a store
/// that ran out of room.
pub fn normalize_notes(notes: Option<&str>) -> Option<String> {
    blank_is_absent(notes).map(|n| text::OUTCOME_NOTES.render(&n))
}

/// Normalize an optional subject — blank is no subject, exactly as blank notes
/// are no notes. A store that kept `Some("")` would render an empty title line
/// and read back as a message that has a subject nobody wrote.
///
/// **No cut here**: a subject is a title the poster wrote to be read whole, and
/// one silently shortened is a different title. Over-length is refused by
/// [`validate_subject`], and the poster shortens it themselves.
pub fn normalize_subject(subject: Option<&str>) -> Option<String> {
    blank_is_absent(subject)
}

/// Blank is absent — the half both of the above share.
fn blank_is_absent(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// A mailbox and what is in it. The counts are the whole point of
/// `list_mailboxes`: what's new, what's seen, what's handled, per box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mailbox {
    pub owner: EntityId,
    /// How many messages sit in each state.
    pub counts: StateCounts,
    /// Cards wearing this box's label that could not be read as messages — a
    /// description hand-edited past parsing, or a card sitting in a column that
    /// is no state. Such a card is invisible to every other verb (not counted,
    /// not delivered, not processable), so this is where its existence is
    /// surfaced: "N unreadable" instead of nothing.
    #[serde(default)]
    pub quarantined: Vec<MessageId>,
}

/// Per-state message counts for one mailbox.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateCounts {
    /// Left, never delivered.
    pub new: usize,
    /// Delivered, not yet acted on.
    pub read: usize,
    /// Acted on — terminal.
    pub processed: usize,
    /// **How many unread messages have been replaced** by a later one from the
    /// same sender. They are beside `new`, not inside it: `new` is what a
    /// delivery would hand over, so every count of mail waiting agrees with
    /// what a reader is given. [`StateCounts::total`] adds them, so nothing in
    /// the box goes uncounted. A delivery lists them apart.
    pub superseded: usize,
}

impl StateCounts {
    /// Count one message into its state's tally.
    pub fn add(&mut self, state: MessageState) {
        match state {
            MessageState::New => self.new += 1,
            MessageState::Read => self.read += 1,
            MessageState::Processed => self.processed += 1,
            MessageState::Superseded => self.superseded += 1,
        }
    }

    /// Every message in the box, whatever its state, replaced or not.
    pub fn total(&self) -> usize {
        self.new + self.superseded + self.read + self.processed
    }
}

/// A message about to be posted — everything but the id, which the store mints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    /// Who it is for: a bot, or a person.
    pub to: EntityId,
    /// The message itself.
    pub body: String,
    /// What it is about, in one line. Optional — see [`validate_subject`].
    pub subject: Option<String>,
    /// Who is sending — caller-declared. Persona resolution is a later
    /// milestone; jojobot records what the caller claims, and says so.
    pub sender: String,
    /// When it was sent. Passed in rather than read off a clock, so the domain
    /// stays deterministic.
    pub sent_at: Timestamp,
    /// The message this one answers, when it answers one.
    ///
    /// **A reference like any other, so it must already exist**: a link to a
    /// message jojobot does not hold is [`MailboxError::UnknownMessage`] and
    /// nothing is written. It carries no semantics beyond itself — it does not
    /// mark the original handled, does not deliver it, and does not oblige
    /// anybody. It says these two messages are one exchange, which is the thing
    /// prose conventions ("report = message 935") could not survive.
    pub in_reply_to: Option<MessageId>,
    /// **The message this one replaces**, when the sender is correcting or
    /// withdrawing one. The store refuses it unless the named message exists,
    /// was sent by this sender and sits in the box this one goes to. See
    /// [`Message::supersedes`].
    pub supersedes: Option<MessageId>,
    /// **The run that posted this**, when one is known.
    pub posted_by_session: Option<String>,
}

/// A message on the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// The store-minted id — what `mark_processed` targets.
    pub id: MessageId,
    /// Whose mail it is.
    pub to: EntityId,
    /// The message body.
    pub body: String,
    /// What it is about, in one line, when the poster gave one. `None` is the
    /// ordinary case — every message written before there was a field for it
    /// has none, and none of them is broken.
    #[serde(default)]
    pub subject: Option<String>,
    /// Who sent it, as the poster declared.
    pub sender: String,
    /// When it was sent.
    pub sent_at: Timestamp,
    /// Which column it sits in.
    pub state: MessageState,
    /// The outcome a consumer recorded when it marked this processed —
    /// including a failure. **A failure is data plus a reply message, never a
    /// state**: there is no `failed` column, because a message whose handling
    /// failed has still been handled, and the retry is a new message.
    pub notes: Option<String>,
    /// The message this one answers, when the poster named one. `None` is the
    /// ordinary case — every message written before there was a field for it
    /// has none, and none of them is broken.
    ///
    /// **A link, not a status.** It says these two are one exchange; it says
    /// nothing about whether either has been handled, and reading it moves
    /// nothing.
    #[serde(default)]
    pub in_reply_to: Option<MessageId>,
    /// **The message this one replaces**, when its sender named one. `None` is
    /// the ordinary case, and every message written before there was a field
    /// for it has none.
    ///
    /// Stored on the NEW message only. What the old one reads is
    /// [`Message::superseded_by`], worked out from this link when the old one
    /// is read, so there is one fact and no second copy to keep in step.
    #[serde(default)]
    pub supersedes: Option<MessageId>,
    /// **The message that replaced this one**, when one did. Never stored: the
    /// store fills it in on read from the replacing message's `supersedes`.
    /// A message replaced twice is refused at the second post, so there is at
    /// most one.
    #[serde(default)]
    pub superseded_by: Option<MessageId>,
    /// **How this message left `new`**, once it has. `None` while it is still
    /// waiting, and `None` for every message delivered before there was a
    /// record of how — neither of those is broken, and neither may be read as
    /// "nobody looked".
    #[serde(default)]
    pub taken_by: Option<TakenBy>,
    /// **What was genuinely waiting in the sender's own box when they sent
    /// this.** See [`NewMessage::sender_mail_waiting_at_send`] — carried
    /// verbatim into storage. `None` for every message posted before this field
    /// existed, and none of them is broken.
    #[serde(default)]
    pub sender_mail_waiting_at_send: Option<usize>,
    /// **The run that posted this.** See [`NewMessage::posted_by_session`] —
    /// carried verbatim into storage. `None` for every message posted before
    /// this column existed, and for one the edge could not resolve; a reader
    /// must treat both exactly alike — never as "posted by my own run".
    #[serde(default)]
    pub posted_by_session: Option<String>,
}

/// **How a message left `new`.**
///
/// A message moves out of `new` when somebody takes delivery, and there are now
/// two ways that happens: somebody went to their box, or somebody posted and
/// their waiting mail came with the answer. Both are real deliveries and both
/// are owed work.
///
/// **It exists because `new` is the only pickup signal a sender has.** Without
/// this, a sender reading `list_sent` sees `read` and concludes somebody looked
/// — when what actually happened is that the recipient posted something
/// unrelated and the mail rode along. Nothing is lost either way, because a
/// message nobody acted on comes back as a leftover; what would be lost is the
/// sender's ability to tell "they have seen this" from "it reached them".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TakenBy {
    /// Somebody opened their box, or took this one message by id. They were
    /// looking.
    Reading,
    /// The owner posted a message and this came back with the answer. It
    /// reached them; nobody went looking for it.
    Posting,
}

impl TakenBy {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            TakenBy::Reading => "reading",
            TakenBy::Posting => "posting",
        }
    }

    /// The way a token names, or nothing when it names none.
    ///
    /// **A token this build does not know reads as nothing rather than as
    /// reading.** Claiming somebody looked is the one answer that cannot be
    /// walked back by a later reader, so an unreadable record says nothing
    /// instead.
    pub fn of_token(token: &str) -> Option<TakenBy> {
        match token.trim() {
            "reading" => Some(TakenBy::Reading),
            "posting" => Some(TakenBy::Posting),
            _ => None,
        }
    }
}

/// One message as `read_mailbox` delivers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivered {
    /// The message, in the state it is in **after** delivery (always `read`).
    pub message: Message,
    /// Whether a previous `read_mailbox` had already handed this over. True
    /// means a consumer took it and never marked it processed — a crash, a
    /// dropped batch, a job that died mid-flight. Delivering it again silently
    /// would make that invisible, which is how leftovers turn into ghosts.
    pub seen_before: bool,
}

/// What `read_mailbox` hands back: every unprocessed message in the box, in the
/// order it was posted, with the leftovers flagged. **A message its sender
/// replaced before anybody took it is superseded, a final state, and is not
/// named here at all** (rule 763); `read_message` still returns it by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    /// Whose mail was read.
    pub to: EntityId,
    /// Everything unprocessed, oldest first.
    pub messages: Vec<Delivered>,
}

impl Delivery {
    /// The messages a previous read had already delivered — the crashed
    /// consumer's leftovers.
    pub fn leftovers(&self) -> impl Iterator<Item = &Delivered> {
        self.messages.iter().filter(|d| d.seen_before)
    }
}

/// Why a mailbox operation failed. Adapters map their transport/parse errors
/// into these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MailboxError {
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The message id is not a well-formed token.
    #[error("invalid message id '{0}': ids are [a-z0-9-]+")]
    InvalidMessageId(String),
    /// The message is malformed for storage.
    #[error("invalid message: {0}")]
    InvalidMessage(String),
    /// The addressed message doesn't exist in any mailbox jojobot manages.
    /// Never created, never guessed at.
    #[error("no message '{attempted}' in any mailbox jojobot manages")]
    UnknownMessage {
        /// The id that missed.
        attempted: String,
    },
    /// The addressed id is **quarantined**: jojobot can see that something with
    /// that id is on a mailbox, and cannot read it as a message — so no verb may
    /// act on it. It is reported wherever a box's counts are (a boot's snapshot,
    /// and `read_mailbox` counting), because it is invisible everywhere else.
    ///
    /// Distinct from [`MailboxError::UnknownMessage`] on purpose. Answering
    /// "no such message" here is a false statement about something jojobot is
    /// looking straight at, and it sends the caller hunting a lost message
    /// instead of reporting the damage that is sitting right there.
    ///
    /// The text says what is wrong and who fixes it, never where it lives —
    /// it must not describe repair in the store's own vocabulary, which
    /// leaks store internals to an agent that must never learn them.
    #[error(
        "message '{attempted}' cannot be read: {reason}. jojobot will not act on a message it \
         cannot parse, and no retry will change that — a person must repair it. Treat whatever \
         it carried as unhandled and say so"
    )]
    Quarantined {
        /// The id that was addressed.
        attempted: String,
        /// Why the card cannot be read.
        reason: String,
    },
    /// **The addressed id was quarantined ON PURPOSE** — a decision a bot
    /// made about its own mail, never damage. Every path that serves
    /// [`MailboxError::Quarantined`] serves this the same way — hidden,
    /// never acted on — but the words are different on purpose: nothing
    /// here is broken, nobody has to repair anything, and the caller reads
    /// who decided and why rather than being told to fetch a person.
    #[error(
        "message '{attempted}' is quarantined: {by} quarantined it, saying \"{reason}\". This \
         was a decision, not damage — there is nothing here to repair."
    )]
    QuarantinedOnPurpose {
        /// The id that was addressed.
        attempted: String,
        /// The box that made the decision.
        by: String,
        /// The reason it gave.
        reason: String,
    },
    /// **A bot tried to quarantine a message that is not in its own box.**
    /// The same ownership `read_mailbox` already enforces by construction —
    /// there is no box argument to get wrong there — enforced here because
    /// `mark_processed` addresses a message by id and a caller could name
    /// one it does not own.
    #[error(
        "message '{attempted}' is in the '{mailbox}' box, not '{by}' — a message is finished or \
         set aside only by the owner of the box it is in"
    )]
    NotYourMessage {
        /// The id that was addressed.
        attempted: String,
        /// The box the message is actually in.
        mailbox: String,
        /// The box that tried.
        by: String,
    },
    /// **A processed message cannot be set aside.** Processed is terminal and its
    /// archive stays readable for ever; no verb lifts a quarantine, so setting
    /// one aside would make a finished record unreadable for good. The one check
    /// is [`refuse_quarantine_of`], which every store calls.
    #[error(
        "message '{attempted}' is already processed and archived: there is nothing left to \
         quarantine, and it stays readable"
    )]
    AlreadyProcessed {
        /// The id that was addressed.
        attempted: String,
    },
    /// **A superseded message cannot be set aside.** It was replaced before anybody
    /// took it, which is final, like processed (rule 763); setting it aside would
    /// make a finished record unreadable for good. The one check is
    /// [`refuse_quarantine_of`], which every store calls.
    #[error(
        "message '{attempted}' was replaced by a later message from its sender before anybody \
         took it, so it is superseded: there is nothing left to quarantine, and it stays \
         readable"
    )]
    AlreadySuperseded {
        /// The id that was addressed.
        attempted: String,
    },
    /// **A message cannot be replaced by this post.** The reason names which
    /// rule held and what to send instead.
    #[error("{0}")]
    CannotSupersede(SupersedeRefusal),
    /// The underlying store failed — it, or the layer that carries and parses
    /// its answers.
    #[error("store error: {0}")]
    Store(String),
    /// **The store was reached and refused the write** on a rule it enforces
    /// itself: see [`crate::memory::MemoryError::Refused`], the same distinction
    /// on this rail. The word is the rule's kind and nothing of the server's own
    /// account.
    #[error(
        "the store refused this write on a rule it enforces ({0}); nothing was written, and \
         sending the same call again will meet the same refusal"
    )]
    Refused(String),
    /// **A write collided with another that landed the same instant** — see
    /// [`crate::memory::MemoryError::Conflict`], the same distinction on
    /// this rail: the store answered correctly and promptly, so this is not
    /// the escalate-to-a-person failure [`MailboxError::Store`] is.
    #[error(
        "this write collided with another that landed the same instant; nothing was written \
         here — the store is working, and retrying the same call is the right response to a \
         transient conflict rather than a mistake in what was sent"
    )]
    Conflict,
    /// The message is a person's, and only that person opens or moves it.
    #[error("message '{0}' is not one any bot reads")]
    Private(MessageId),
    /// Nobody of this name has mail.
    #[error("nobody who has mail answers to '{0}'")]
    NoReader(EntityId),
    /// **A mention this process cannot tell from an ordinary word**, because
    /// it has loaded no kinds at all. The same failure
    /// [`crate::memory::MemoryError::KindsNeverLoaded`] names on the memory
    /// rail, carried here because a message body, subject and notes hold
    /// mentions on the same terms a claim's words do.
    #[error("{}", crate::memory::kinds::NotAKind::SetNeverLoaded)]
    KindsNeverLoaded,
}

/// What the save of a change answers, as mail says it.
impl From<MemoryError> for MailboxError {
    fn from(error: MemoryError) -> Self {
        match error {
            MemoryError::Indeterminate => Self::Indeterminate,
            MemoryError::Conflict => Self::Conflict,
            MemoryError::Refused(reason) => Self::Refused(reason),
            MemoryError::Store(why) => Self::Store(why),
            other => Self::Store(other.to_string()),
        }
    }
}

/// **Why a post may not replace the message it names.** The id names a message
/// that exists, so the other refusals are the rules about whose message it is
/// and where it sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupersedeRefusal {
    /// Another sender sent it. Only a sender replaces their own message.
    OtherSender {
        /// The message named.
        attempted: String,
    },
    /// It sits in another box. A message is replaced in the box it was sent to.
    OtherBox {
        /// The message named.
        attempted: String,
        /// The box it sits in.
        sits_in: String,
        /// The box this post goes to.
        posting_into: String,
    },
    /// A message already replaced it, so a second replacement would leave two.
    AlreadySuperseded {
        /// The message named.
        attempted: String,
        /// The message that replaced it.
        by: String,
    },
}

impl SupersedeRefusal {
    /// The id of the message the post tried to replace.
    pub fn attempted(&self) -> &str {
        match self {
            SupersedeRefusal::OtherSender { attempted }
            | SupersedeRefusal::OtherBox { attempted, .. }
            | SupersedeRefusal::AlreadySuperseded { attempted, .. } => attempted,
        }
    }
}

impl std::fmt::Display for SupersedeRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SupersedeRefusal::OtherSender { attempted } => write!(
                f,
                "message '{attempted}' was sent by somebody else, and only a sender replaces \
                 their own message. Nothing was written. To answer it, post a new message with \
                 in_reply_to naming it"
            ),
            SupersedeRefusal::OtherBox {
                attempted,
                sits_in,
                posting_into,
            } => write!(
                f,
                "message '{attempted}' sits in the '{sits_in}' box and this post goes to \
                 '{posting_into}'. A message is replaced in the box it was sent to. Nothing was \
                 written. To replace it, post the new message to the same bot; to send something \
                 elsewhere, drop supersedes"
            ),
            SupersedeRefusal::AlreadySuperseded { attempted, by } => write!(
                f,
                "message '{attempted}' was already replaced by '{by}', and a second replacement \
                 would leave two. Nothing was written. Replace '{by}' instead, which is the \
                 newest"
            ),
        }
    }
}

/// **What kind of change a message event records.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageEventKind {
    /// A message went from `new` to `read`.
    Read,
    /// A message was marked `processed`, again or for the first time.
    Processed,
    /// A message was set aside on purpose.
    Quarantined,
}

impl MessageEventKind {
    /// The token the store keeps.
    pub fn as_token(self) -> &'static str {
        match self {
            MessageEventKind::Read => "read",
            MessageEventKind::Processed => "processed",
            MessageEventKind::Quarantined => "quarantined",
        }
    }

    /// Parse a stored token; `None` for one this build does not know.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "read" => Some(MessageEventKind::Read),
            "processed" => Some(MessageEventKind::Processed),
            "quarantined" => Some(MessageEventKind::Quarantined),
            _ => None,
        }
    }
}

/// **One change of state, as it happened.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageEvent {
    /// Which change this is for the message, counting from one.
    pub ordinal: usize,
    /// What kind of change.
    pub kind: MessageEventKind,
    /// When it happened.
    pub at: Timestamp,
    /// **The run that made it**, by its public name. `None` for a change no run
    /// was known for.
    pub by_session: Option<String>,
    /// **The box the change was made through**: the box a delivery read, the box
    /// the message was filed in for a read of one or a retirement, and the box
    /// that decided for a quarantine.
    pub by_box: String,
    /// **The state the message held before this change.** A quarantine keeps
    /// the state the message was set aside from, which the message itself no
    /// longer says.
    pub prior_state: MessageState,
    /// **The notes this change was given**, and `None` when the caller gave
    /// none. The message's own notes may carry an earlier call's forward;
    /// the event says only what this call sent.
    pub notes: Option<String>,
    /// The reason a quarantine gave.
    pub reason: Option<String>,
}

/// **What a deliberate quarantine actually wrote**, read back rather than
/// assumed — the same discipline every write on this rail keeps: the caller
/// gets the receipt, not a promise that its own inputs landed unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quarantined {
    /// The id that was quarantined.
    pub id: MessageId,
    /// Whose mail it was, who set it aside.
    pub owner: EntityId,
    /// The reason it gave.
    pub reason: String,
    /// When the decision landed.
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A box is named for its owner, and the two kinds can never share a
    /// name.** A bot's box wears the bare slug and a person's wears the kind's
    /// word first, so the person `milhouse` and the bot `milhouse` own two different
    /// boxes.
    #[test]
    fn a_persons_box_and_a_bots_wear_different_names_for_the_same_slug() {
        let named = |owner: &str| box_name(&EntityId(owner.into()));
        assert_eq!(named("bot:milhouse"), "milhouse");
        assert_eq!(named("person:milhouse"), "person-milhouse");
    }

    #[test]
    fn the_three_states_round_trip_and_the_set_is_closed() {
        for state in MessageState::ALL {
            assert_eq!(MessageState::from_token(state.as_token()), Some(state));
        }
        assert_eq!(MessageState::ALL.len(), 3, "three columns, no more");
        for unknown in ["done", "New", "", "backlog", "unread"] {
            assert_eq!(
                MessageState::from_token(unknown),
                None,
                "{unknown:?} is not a state"
            );
        }
        // The funnel order is the column order a board carries, in the order it
        // carries them — each adapter names its own, so this is what they are
        // named after rather than what walks them.
        assert_eq!(
            MessageState::ALL.map(|s| s.as_token()),
            ["new", "read", "processed"]
        );
    }

    /// **The upgrade hazard, made a case rather than left a comment.** A
    /// binary that predates the deliberate-quarantine feature has never heard
    /// of [`QUARANTINE_STATE_TOKEN`], and this is exactly what it does with a
    /// column value it does not recognize: [`MessageState::from_token`]
    /// answers `None`, the same as for any other unknown token, and the
    /// caller's existing unreadable-card branch takes it — never a crash,
    /// never a state it silently mis-files as `new` or `read`. Deliberately
    /// pinned against the SAME set the closed-set test above pins, so a
    /// future variant added to `ALL` that happened to collide would fail
    /// here first.
    #[test]
    fn the_quarantine_token_is_deliberately_outside_the_closed_set() {
        assert!(
            !MessageState::ALL
                .map(|s| s.as_token())
                .contains(&QUARANTINE_STATE_TOKEN),
            "a real state and the quarantine marker must never share a token"
        );
        assert_eq!(
            MessageState::from_token(QUARANTINE_STATE_TOKEN),
            None,
            "an older binary reading this token must land on the same 'unrecognized' \
             answer it already gives any other value it does not know"
        );
    }

    /// `processed` is the one terminal state, so it is the one a read does not
    /// deliver. Everything else is still owed work.
    #[test]
    fn only_processed_is_out_of_the_delivery_set() {
        assert!(MessageState::New.is_unprocessed());
        assert!(MessageState::Read.is_unprocessed());
        assert!(!MessageState::Processed.is_unprocessed());
    }

    /// A subject rides in the machine block and in the card title, so it obeys
    /// the one-plain-line rule every other block field obeys. Absent and blank
    /// are both fine — a message without a subject is ordinary.
    #[test]
    fn a_subject_is_optional_and_one_plain_line() {
        assert!(validate_subject(None).is_ok());
        assert!(validate_subject(Some("")).is_ok(), "blank is no subject");
        assert!(validate_subject(Some("the shipment landed")).is_ok());
        for bad in ["two\nlines", "carriage\rreturn", "back`tick"] {
            assert!(
                validate_subject(Some(bad)).is_err(),
                "must refuse the subject {bad:?}"
            );
        }
        assert!(validate_subject(Some(&"x".repeat(120))).is_ok());
        let refused = validate_subject(Some(&"x".repeat(121))).expect_err("and it is capped");
        let said = refused.to_string();
        assert!(
            said.contains("120"),
            "the refusal must name the limit a caller has to write under: {said}"
        );

        assert_eq!(
            normalize_subject(Some("  the shipment  ")),
            Some("the shipment".into())
        );
        assert_eq!(normalize_subject(Some("   ")), None);
        assert_eq!(normalize_subject(None), None);
    }

    /// Every field that rides in the machine block is one plain line, for the
    /// reason the Memory codec refuses a bare CR in a table cell: a newline
    /// forges a field, and a backtick closes the fence around it. A **body** is
    /// the exception — a message is prose, and prose has paragraphs.
    #[test]
    fn machine_block_fields_are_one_line_but_a_body_is_prose() {
        assert!(validate_sender("alpha").is_ok());
        for bad in ["", "   ", "two\nlines", "carriage\rreturn", "back`tick"] {
            assert!(
                validate_sender(bad).is_err(),
                "must refuse the sender {bad:?}"
            );
        }

        assert!(validate_body("a message\n\nwith paragraphs").is_ok());
        assert!(
            validate_body("   ").is_err(),
            "an empty body is not a message"
        );

        assert!(validate_notes(None).is_ok());
        assert!(validate_notes(Some("drained into the journal")).is_ok());
        assert!(validate_notes(Some("")).is_ok(), "blank notes are no notes");
        assert!(validate_notes(Some("two\nlines")).is_err());
    }

    /// 🚨 **A refusal names the way forward.** A caller told only "too long"
    /// has no idea what "fixed" means and is left guessing at the bar — the
    /// same guess a capable model made twice, in production, before landing
    /// under it.
    #[test]
    fn a_sender_past_the_limit_is_told_the_limit() {
        assert!(validate_sender(&"x".repeat(120)).is_ok());
        let refused = validate_sender(&"x".repeat(121)).expect_err("and it is capped");
        let said = refused.to_string();
        assert!(
            said.contains("120"),
            "the refusal must name the limit a caller has to write under: {said}"
        );
    }

    #[test]
    fn a_message_id_past_the_limit_is_told_the_limit_and_the_length_it_sent() {
        assert!(validate_message_id(&MessageId("a".repeat(64))).is_ok());
        let refused =
            validate_message_id(&MessageId("a".repeat(65))).expect_err("and it is capped");
        let said = refused.to_string();
        assert!(
            said.contains("64"),
            "must name the cap a caller writes under: {said}"
        );
        assert!(
            said.contains("65"),
            "must name the length actually sent: {said}"
        );
    }

    #[test]
    fn a_message_id_is_a_narrow_token() {
        assert!(validate_message_id(&MessageId("4212".into())).is_ok());
        for bad in ["", "../42", "4 2", "42;drop", "4\n2"] {
            assert!(
                validate_message_id(&MessageId(bad.into())).is_err(),
                "must reject {bad:?}"
            );
        }
    }

    #[test]
    fn counts_tally_per_state() {
        let mut counts = StateCounts::default();
        counts.add(MessageState::New);
        counts.add(MessageState::New);
        counts.add(MessageState::Read);
        counts.add(MessageState::Processed);
        assert_eq!(counts.new, 2);
        assert_eq!(counts.read, 1);
        assert_eq!(counts.processed, 1);
        assert_eq!(counts.total(), 4);
    }
}
