//! Mailboxes — leave a message in any box; see what's new, what's seen, what's
//! handled.
//!
//! A **bounded context beside Memory**, not an extension of it: nothing here is
//! an entity or a fact, and no type crosses between the two. A mailbox is a
//! named box; a message is one card in it; and **the column a message sits in IS
//! its state** — `new → read → processed`, with `processed` terminal (archive
//! semantics; nothing is ever deleted).
//!
//! Two invariants shape the whole context:
//!
//! * **a typo must never mint a box.** `post_message` into an unknown mailbox
//!   comes back [`Guarded::Blocked`] with candidates; only `create_mailbox`
//!   brings one into existence — the same detection-without-inference the Memory
//!   write guard runs, in this context's vocabulary.
//! * **delivery is not consumption.** `read_mailbox` hands over everything
//!   unprocessed and moves `new → read`; a consumer marks a message processed
//!   only *after* acting on it, so a crash leaves the message visible as
//!   already-seen rather than silently dropped. **The one exception is a
//!   message its sender replaced before anybody took it**: it stays in `new`,
//!   is not delivered, and the delivery names it apart.
//!
//! **This is user-agnostic software: no user PII, fixtures included.** Mailbox
//! names and senders in tests and examples are openly fictional or generic.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::memory::{EntityId, guard as memory_guard};
use crate::text;

pub mod event;
pub mod guard;
pub mod mention;
pub mod quote;
pub mod visibility;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// The name of a mailbox — the box a message is left in.
///
/// The grammar is the Memory handle's slug charset, `[a-z0-9-]+`, for the same
/// three reasons: a name has exactly one spelling (so two sessions can't create
/// `Inbox` and `inbox`), it cannot forge markup in a card, and it is what makes
/// near-miss screening meaningful — an edit distance between free-form titles
/// with mixed case and punctuation measures typography, not intent.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MailboxName(pub String);

impl MailboxName {
    /// Borrow the underlying name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl MailboxName {
    /// **The name the box of this owner wears**: a bot's box is named for its
    /// bare slug, and a person's for the kind's word and the slug, so the two
    /// can never be the same name. Derived from the owner and never chosen,
    /// which is why a box that follows its owner through a rename can be named
    /// again without asking anybody.
    pub fn named_for(owner: &EntityId) -> Self {
        match owner.kind() == Some(crate::memory::EntityKind::PERSON) {
            true => MailboxName(format!("person-{}", owner.slug())),
            false => MailboxName(owner.slug().to_string()),
        }
    }
}

impl std::fmt::Display for MailboxName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A message's id — minted by the store, opaque to the domain. Digits in the
/// store adapter; validated as a narrow token here so an id arriving from a
/// client can never carry a path segment, a quote, or a newline into a URL or a
/// card.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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

/// Validate a mailbox name before it is written or looked up anywhere.
///
/// **Length is checked apart from the charset**, and named when it is the
/// fault: folding both into one boolean left a name refused purely for being
/// too long indistinguishable from one refused for a bad character, telling a
/// caller only "names are [a-z0-9-]+" and nothing about the cap it also has
/// to write under.
pub fn validate_mailbox_name(name: &MailboxName) -> Result<(), MailboxError> {
    let n = name.as_str();
    if n.chars().count() > 64 {
        return Err(MailboxError::InvalidMessage(format!(
            "a mailbox name may be 64 characters and this one is {}",
            n.chars().count()
        )));
    }
    let ok = !n.is_empty()
        && n.bytes().all(is_slug_byte)
        && n.starts_with(|c: char| c.is_ascii_alphanumeric())
        && n.ends_with(|c: char| c.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(MailboxError::InvalidName(n.to_string()))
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

/// **Does this owner exist, and what is near it.** The whole surface, and
/// deliberately the whole surface.
///
/// A box is created FOR somebody, so the mail context has to answer one
/// question about the entity world: does this handle resolve. The two contexts
/// sit in stores of their own, so no adapter can answer it by reading an index
/// it already has. The question needs a name, and this is it.
///
/// **It is not the Memory port with a smaller name.** It cannot fetch a fact, a
/// kind, an edge or a record; it answers existence and hands back what Memory's
/// own screen found nearby, which is exactly what a [`Guarded::UnknownOwner`]
/// carries and nothing more. The moment something wants more than that through
/// here, that is a different design and it stops rather than widening this.
#[async_trait::async_trait]
pub trait OwnerIndex: Send + Sync {
    /// Whether `owner` resolves, and the nearest handles if it does not.
    ///
    /// A store that cannot be reached is an error rather than "no": answering
    /// "that owner does not exist" because the entity world is down would
    /// refuse a legitimate creation and tell the caller a falsehood about their
    /// own roster.
    async fn look_up(&self, owner: &EntityId) -> Result<OwnerLookup, MailboxError>;
}

/// What [`OwnerIndex::look_up`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerLookup {
    /// The handle resolves. Nothing else about the entity is reported, because
    /// nothing else is this port's business.
    Known,
    /// It does not, and these are the entities it might have meant — Memory's
    /// own screen, so a typo comes back with the handle it probably meant.
    Unknown(Vec<memory_guard::EntityMatch>),
}

/// A mailbox and what is in it. The counts are the whole point of
/// `list_mailboxes`: what's new, what's seen, what's handled, per box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mailbox {
    /// The box's name.
    pub name: MailboxName,
    /// Whose box it is. Stated once, here, and nowhere else — a mailbox
    /// cannot exist without an owner, so this is never absent. It must never
    /// also live as a claim on the owner's own entity record: a bot's
    /// children are its sessions and its mailbox, and a child with no parent
    /// is a state the system refuses to enter.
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

impl Mailbox {
    /// **Whether this is a person's box rather than a bot's.** Mail in it is
    /// written to the person and read by nobody who speaks through this
    /// surface: every read path asks this one question and refuses on yes.
    ///
    /// The rule is the owner's kind, so it needs no column and no list of
    /// names. An owner whose kind cannot be read is not private by guess; no
    /// box can be made for one, because the create guard resolves its owner.
    pub fn is_private(&self) -> bool {
        self.owner.kind() == Some(crate::memory::EntityKind::PERSON)
    }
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
    /// The box to leave it in. **It must already exist**; this verb never
    /// creates one.
    pub mailbox: MailboxName,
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
    /// **What was genuinely waiting in the SENDER's own box at the moment they
    /// sent this** — the same number the status bar would have shown them, read
    /// before this post could touch it. `None` when jojobot could not tell (no
    /// session, no box, an unreadable board); `Some(0)` is a real answer, not a
    /// gap.
    ///
    /// Stamped at the edge, like `sent_at`: the domain stays free of the board
    /// read this needs, so the caller supplies what it already asked the board
    /// for. It travels with the message so a reader — never the sender, who
    /// wrote the prose from memory — can check a claim about the sender's own
    /// mail against what was actually true when they hit send.
    pub sender_mail_waiting_at_send: Option<usize>,
    /// **The id of the RUN that posted this** — an opaque token to this
    /// module, stamped at the edge exactly as `sender_mail_waiting_at_send`
    /// is: this bounded context knows nothing of a session, only that
    /// something identifies one. `None` when the edge could not resolve one.
    pub posted_by_session: Option<String>,
}

/// A message on the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// The store-minted id — what `mark_processed` targets.
    pub id: MessageId,
    /// The box it is in.
    pub mailbox: MailboxName,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    /// The box that was read.
    pub mailbox: MailboxName,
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

/// The result of a write that names a mailbox: it either happened, or the guard
/// stopped it and is asking. Modelled as a value rather than an error for the
/// same reason Memory's is — a blocked write is a decision the caller owes, not
/// a failure to log and move past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guarded<T> {
    /// No suspicion, or the caller had already resolved it: this is the record.
    Written(T),
    /// **Nothing was written.** A creation takes a different name; a write that
    /// only *names* a box takes an existing name or a `create_mailbox` first,
    /// because it cannot create one. `candidates` may be empty — an
    /// unrecognized name is blocked whether or not anything resembles it.
    Blocked {
        /// The name the caller tried to write.
        attempted: MailboxName,
        /// What the guard found, strongest first.
        candidates: Vec<guard::MailboxMatch>,
    },
    /// **Nothing was written: the owner does not exist.** A box is created
    /// *for* somebody, so an owner jojobot cannot resolve is the same class of
    /// refusal as a capture's unknown subject — report, never provision.
    ///
    /// Its own variant rather than a [`Guarded::Blocked`] with entity handles
    /// stuffed into a mailbox-shaped field: an owner that does not resolve is
    /// not a near-miss on a box name, and a type that said so would be lying
    /// about which of the two the caller got wrong. The candidates are the ones
    /// Memory's own screen finds, so a typo comes back with the handle it
    /// probably meant rather than a shrug.
    UnknownOwner {
        /// The owner the caller named.
        attempted: EntityId,
        /// What Memory's guard found nearby, strongest first.
        candidates: Vec<memory_guard::EntityMatch>,
    },
}

impl<T> Guarded<T> {
    /// The written record, or `None` if the guard blocked the write.
    pub fn written(self) -> Option<T> {
        match self {
            Guarded::Written(v) => Some(v),
            Guarded::Blocked { .. } | Guarded::UnknownOwner { .. } => None,
        }
    }
}

/// Why a mailbox operation failed. Adapters map their transport/parse errors
/// into these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MailboxError {
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The mailbox name is not well-formed.
    #[error("invalid mailbox name '{0}': names are [a-z0-9-]+, starting and ending alphanumeric")]
    InvalidName(String),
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
    /// **An owner holds more than one mailbox**, so a rename cannot tell
    /// which one to follow. A box is opened once, with the bot that owns it
    /// (M4); more than one for the same owner is damage from before this
    /// guard existed, not a state this call can resolve by picking one.
    #[error(
        "{owner} owns {} mailboxes, not one, so a rename cannot tell which one to follow: {}. \
         This is damage from before this guard existed — a person has to decide which box is \
         the real one before the rename can proceed",
        names.len(),
        names.join(", ")
    )]
    OwnerHasMultipleBoxes {
        /// The owner more than one box answers to.
        owner: String,
        /// Every name found for it.
        names: Vec<String>,
    },
    /// **The destination name is already worn by a different box.** A
    /// mailbox's name is its owner's slug, and two different owners cannot
    /// share one — the same rule [`Mailboxes::create_mailbox`] screens for,
    /// reached here from the write a rename makes: a name already taken,
    /// discovered before anything moves rather than as a duplicate-key
    /// failure after it does.
    #[error(
        "the mailbox name '{attempted}' already belongs to {held_by}, so this rename would \
         collide with it. Choose a destination whose slug is not already a mailbox name"
    )]
    NameTaken {
        /// The name the rename tried to take.
        attempted: String,
        /// Who already holds it.
        held_by: String,
    },
    /// **A mention this process cannot tell from an ordinary word**, because
    /// it has loaded no kinds at all. The same failure
    /// [`crate::memory::MemoryError::KindsNeverLoaded`] names on the memory
    /// rail, carried here because a message body, subject and notes hold
    /// mentions on the same terms a claim's words do.
    #[error("{}", crate::memory::kinds::NotAKind::SetNeverLoaded)]
    KindsNeverLoaded,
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

/// The Mailboxes port — five verbs over boxes and the messages in them. A
/// store-backed adapter stands behind it in production; a fake stands behind it
/// in tests. Three invariants bind every adapter:
///
/// * **a write is reported successful only once it has landed** — read back
///   through the read path, or carried by a transaction that either commits or
///   does not. Which of the two is the store's business; that a caller told
///   `Written` can read it back is the port's.
/// * **the guard is on the write path** — a write that names a mailbox screens
///   against the live list first, so it cannot be skipped by a caller who forgot.
/// * **never create on a miss** — an unknown mailbox comes back blocked with the
///   nearest candidates. Only [`create_mailbox`](Mailboxes::create_mailbox)
///   brings a box into existence, because a typo that mints a box is a message
///   posted where nobody is listening.
#[jojobot_forward::port(
    callback = forward_mailboxes,
    scope = "mailbox",
    uses(
        ::jiff::civil::Date,
    )
)]
pub trait Mailboxes: Send + Sync {
    /// **How many times this port has been written through, when it counts.**
    /// A reader that keeps something current from the board asks it instead of
    /// reading the board: the same number twice means nothing changed in
    /// between. `None` — the default — says this port keeps no count, so a
    /// reader must read the board to know. ⚠️ **A wrapper must forward it**:
    /// one that leaves the default hides the count of the port beneath.
    fn changes(&self) -> Option<u64> {
        None
    }

    /// Create a mailbox. Screened against the existing names, so one that looks
    /// like a box already there comes back [`Guarded::Blocked`] with candidates.
    /// `override_token` is the token THIS refusal minted, handed back: it
    /// lifts the near/containment screen (so `worker-2` is creatable beside
    /// `worker-1`), and never an exact name — that box already exists. A token
    /// from another refusal, or one nobody minted, lifts nothing.
    /// **A mailbox is created FOR somebody.** The owner is an input, not
    /// something discovered later: an owner that does not exist comes back
    /// [`Guarded::UnknownOwner`], and there is no way to mint an unowned box —
    /// no default, no `Option`, no claim added afterwards.
    async fn create_mailbox(
        &self,
        name: &MailboxName,
        owner: &EntityId,
        override_token: Option<&str>,
    ) -> Result<Guarded<Mailbox>, MailboxError>;

    /// **Repoint an existing mailbox onto the handle its owner now answers
    /// to** — the mail world's half of a rename, called after the entity
    /// world's own rename has already landed.
    ///
    /// Nothing here shares a key with the entity world: `owner` holds the
    /// bot's handle as plain text, and `name` holds its slug alone, so both
    /// drift the moment a rename moves either — this is what keeps a
    /// renamed bot finding its existing box on its next boot, rather than a
    /// boot that finds no box owned by the new handle and heals a second,
    /// empty one beside the first (see rule 236's own boot-repair path).
    ///
    /// **A guarded write, on a key of its own.** The entity side already
    /// screened the destination HANDLE; the mailbox `name` is the slug
    /// alone, a different key nothing else checks, and a rename onto a slug
    /// a different box already wears is refused here —
    /// [`MailboxError::NameTaken`] — rather than reaching the table's own
    /// primary key as a duplicate-key failure after the entity has already
    /// moved. If the SLUG changed, the box's own name moves with it, since a
    /// mailbox's name IS its owner's slug and nothing else; every message
    /// and quarantine card filed under the old name follows.
    ///
    /// **Also guarded against an owner holding more than one box** — nothing
    /// makes `owner` unique, so more than one row can answer to it, and this
    /// refuses ([`MailboxError::OwnerHasMultipleBoxes`]) rather than
    /// repointing one silently and orphaning the rest.
    ///
    /// **`None` if the bot owned no box.** A mailbox is opened with the bot
    /// that owns it (M4), so an owner with none is a boot that has not
    /// healed it yet, not a condition this call should raise as an error.
    async fn repoint_owner(
        &self,
        from: &EntityId,
        to: &EntityId,
    ) -> Result<Option<Mailbox>, MailboxError>;

    /// Every mailbox jojobot manages, with per-state counts.
    async fn list_mailboxes(&self) -> Result<Vec<Mailbox>, MailboxError>;

    /// Every readable message in every box, whatever its state — what the search
    /// projection is built from, and nothing else's business.
    ///
    /// **A read, not a delivery**: nothing moves, nothing is marked, and a
    /// message returned here is not owed to anybody. That is what makes it safe
    /// to run over the whole board at boot. Quarantined cards are absent for the
    /// reason they are absent everywhere else — jojobot cannot read them, so it
    /// has nothing to index.
    async fn scan_messages(&self) -> Result<Vec<Message>, MailboxError>;

    /// **One readable message by its id, from whatever box and in whatever
    /// state**, or `None` when no readable message wears it. A read, not a
    /// delivery, like [`Mailboxes::scan_messages`]: nothing moves.
    ///
    /// **Asked of the store by id.** A caller that wants one message must not
    /// pay for every message ever sent.
    async fn message_by_id(&self, id: &MessageId) -> Result<Option<Message>, MailboxError>;

    /// **The readable messages among these ids, from whatever box and in whatever
    /// state**, in the order [`Mailboxes::scan_messages`] returns them. An id that
    /// names no readable message is absent from the answer. A read, not a
    /// delivery: nothing moves.
    ///
    /// **Asked of the store once for all of them.** This is the one place a set
    /// of held messages is read by id (rule 498): a caller that checks N messages
    /// makes one call, never N calls of [`Mailboxes::message_by_id`].
    async fn messages_by_id(&self, ids: &[MessageId]) -> Result<Vec<Message>, MailboxError>;

    /// **Every readable message sent under any of these `senders`**, in any
    /// box and any state, in the order [`Mailboxes::scan_messages`] returns
    /// them. A read, not a delivery.
    ///
    /// **More than one spelling, because a sender is stored under the permanent
    /// id of whoever wrote it, or as a plain handle when it was written before
    /// that existed.** A caller that knows one person by several spellings asks
    /// for all of them in one read.
    ///
    /// **Asked of the store by sender**, so a sender's own list does not read
    /// everybody's mail.
    async fn sent_by(&self, senders: &[&str]) -> Result<Vec<Message>, MailboxError>;

    /// Leave a message in a box, filed in `new`. **The mailbox must already
    /// exist** — an unknown name comes back [`Guarded::Blocked`], never a new box.
    ///
    /// The returned message carries **the state the store read back**, which is
    /// not always `new`: somebody picking the message up off the board between
    /// the write and its verification leaves it in `read`, and that is this
    /// verb succeeding — the message exists and someone has it — not a failure
    /// to file it. An adapter that serializes its own verbs narrows that
    /// somebody down to a person editing the record underneath by hand.
    ///
    /// **`supersedes` is judged here, in the store's own write**, on the message
    /// as it stands: it must exist ([`MailboxError::UnknownMessage`]), have the
    /// same sender and sit in the same box, and nothing may have replaced it
    /// already ([`MailboxError::CannotSupersede`]). Nothing is written on a
    /// refusal.
    async fn post_message(&self, message: NewMessage) -> Result<Guarded<Message>, MailboxError>;

    /// Deliver everything unprocessed in a box — messages in `new` and messages
    /// a previous read already handed over — and move `new → read`. There is no
    /// peek/take split: reading IS taking delivery, and the state moves with it.
    ///
    /// **A message in `new` that a later message of the same sender replaced
    /// is withheld.** It is not delivered, does not move to `read`, and comes
    /// back under [`Delivery::superseded`] with the id that replaced it. A
    /// replaced message that was already taken is delivered as any leftover is.
    ///
    /// **A message that reaches `processed` while the delivery is in flight is
    /// dropped from it.** Somebody handled it; handing it over anyway would put
    /// an already-processed message into a consumer's batch flagged as fresh
    /// mail, which is the double-processing this context exists to prevent.
    ///
    /// `taken_by` says HOW the delivery happened, and it is an argument rather
    /// than something this decides: the store cannot tell whether somebody
    /// opened their box or posted and had their mail come back with the
    /// answer, and that difference is the only pickup signal a sender has.
    async fn read_mailbox(
        &self,
        name: &MailboxName,
        taken_by: TakenBy,
        acting: Acting<'_>,
    ) -> Result<Guarded<Delivery>, MailboxError>;

    /// A held delivery that changes no message. `None` needs the delivering path;
    /// a cache can answer this without joining a pending write on another rail.
    async fn unchanged_delivery(
        &self,
        _name: &MailboxName,
        _taken_by: TakenBy,
    ) -> Result<Option<Delivery>, MailboxError> {
        Ok(None)
    }

    /// Take delivery of **one** message by id, moving that one `new → read` and
    /// leaving the rest of its box exactly where it is.
    ///
    /// The selective half of [`read_mailbox`](Mailboxes::read_mailbox), with the
    /// same envelope: a consumer that wants one filed message — the one a
    /// `search` hit named — should not have to take delivery of, and thereby
    /// own, everything else in the box.
    ///
    /// **A `processed` message comes back unchanged.** Processed is terminal, so
    /// reading one is reading an archive, not taking delivery; it is handed over
    /// in the state it is in, flagged `seen_before`. An id that names nothing is
    /// [`MailboxError::UnknownMessage`] and an id naming an unreadable card is
    /// [`MailboxError::Quarantined`] — the same two answers `mark_processed`
    /// gives, because they are the same two conditions.
    async fn read_message(
        &self,
        id: &MessageId,
        acting: Acting<'_>,
    ) -> Result<Delivered, MailboxError>;

    /// Move a message to `processed`, optionally recording the outcome.
    /// Terminal: nothing is deleted, and nothing moves out of `processed`.
    /// Refused with [`MailboxError::NotYourMessage`] unless `by` is the box the
    /// message is filed in: mail is finished from its own box only, as it is
    /// quarantined.
    async fn mark_processed(
        &self,
        id: &MessageId,
        by: &MailboxName,
        notes: Option<&str>,
        acting: Acting<'_>,
    ) -> Result<Message, MailboxError>;

    /// **Quarantine a message ON PURPOSE — a decision, not damage.** Refused
    /// with [`MailboxError::NotYourMessage`] unless `by` owns the box the
    /// message is filed in: a bot may quarantine only its own mail. Refused
    /// with [`MailboxError::UnknownMessage`] or
    /// [`MailboxError::Quarantined`] exactly where `mark_processed` would be
    /// — the same id has to mean the same thing to both verbs.
    ///
    /// Terminal, like `mark_processed`: nothing is deleted. Lifting a
    /// quarantine is not a verb this trait has yet.
    async fn quarantine(
        &self,
        id: &MessageId,
        by: &MailboxName,
        reason: &str,
        acting: Acting<'_>,
    ) -> Result<Quarantined, MailboxError>;

    /// **Every change of state a message went through, in the order they
    /// happened** — each naming the run that made it, when, and the state it
    /// left. A read, not a delivery: nothing moves, and the message's own state
    /// is read by the verbs above.
    ///
    /// **A message changed before the store kept events has none**, and an empty
    /// answer says nothing was recorded, never that nothing happened. An id that
    /// names no message is [`MailboxError::UnknownMessage`]. **A quarantined
    /// message is answered**: its events are the account of why it left the
    /// board, so this does not refuse it the way a delivery does.
    async fn message_history(&self, id: &MessageId) -> Result<Vec<MessageEvent>, MailboxError>;

    /// **Every message's events, in one read**, for the image that answers
    /// [`Self::message_history`] from memory. One entry for each message that
    /// has any, its events in the order they happened; a message with none is
    /// not listed. A read, like the history of one message, and the events are
    /// as the store holds them: nothing here renders a handle.
    async fn scan_message_events(
        &self,
    ) -> Result<Vec<(MessageId, Vec<MessageEvent>)>, MailboxError>;
}

/// **Who made a change to a message, and when.**
///
/// One argument for the two things every verb that moves a message's state needs
/// to record, so a verb is not widened twice. `session` is the run's public name,
/// as [`NewMessage::posted_by_session`] is, and never the key the caller sent.
/// It is `None` when the caller has no run yet, which a run that has only read
/// is: a run's record is made by its first write. **A change nobody can name a
/// run for is recorded without one**, and reads as unattributed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acting<'a> {
    /// The run that made the change.
    pub session: Option<&'a str>,
    /// The moment the change was made, on the server's own clock.
    pub at: Timestamp,
}

impl<'a> Acting<'a> {
    /// A change made by no run known to the store, at `at`.
    pub fn unnamed(at: Timestamp) -> Self {
        Acting { session: None, at }
    }

    /// A change made by `session`, at `at`.
    pub fn by(session: &'a str, at: Timestamp) -> Self {
        Acting {
            session: Some(session),
            at,
        }
    }

    /// **A change by nobody in particular, at the start of time.** For a case
    /// that is about something other than who moved a message or when.
    #[cfg(any(test, feature = "testing"))]
    pub fn anyone_anytime() -> Self {
        Acting::unnamed(Timestamp::UNIX_EPOCH)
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
    pub by_box: Option<MailboxName>,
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
    /// The box the message was filed in — read back, not the caller's own
    /// claim, though the write refuses unless the two already agree.
    pub mailbox: MailboxName,
    /// The box that made the decision.
    pub by: String,
    /// The reason it gave.
    pub reason: String,
    /// When the decision landed.
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::testing::{InMemoryMailboxes, contract};
    use super::*;

    /// **A box is named for its owner, and the two kinds can never share a
    /// name.** A bot's box wears the bare slug and a person's wears the kind's
    /// word first, so the person `milhouse` and the bot `milhouse` own two different
    /// boxes.
    #[test]
    fn a_persons_box_and_a_bots_wear_different_names_for_the_same_slug() {
        crate::memory::kinds::load_shipped();
        let named = |owner: &str| MailboxName::named_for(&EntityId(owner.into()));
        assert_eq!(named("bot:milhouse").as_str(), "milhouse");
        assert_eq!(named("person:milhouse").as_str(), "person-milhouse");
    }

    /// **A box owned by a person is private; a box owned by a bot is not.** The
    /// rule is the owner's kind and nothing else, so it needs no column and no
    /// list of names, and a box nobody could have named in advance is still
    /// covered the moment its owner is a person.
    #[test]
    fn a_box_is_private_when_a_person_owns_it() {
        crate::memory::kinds::load_shipped();
        let held = |owner: &str| Mailbox {
            name: MailboxName("anything".into()),
            owner: EntityId(owner.into()),
            counts: StateCounts::default(),
            quarantined: Vec::new(),
        };
        assert!(held("person:milhouse").is_private());
        assert!(!held("bot:epsilon").is_private());
        // An owner this process cannot read the kind of is not private by guess:
        // the answer is the kind's, and a hand-edited id has none.
        assert!(!held("nonsense").is_private());
    }

    /// The full behavioural contract holds for the fake — the same suite the
    /// store's own adapter runs against, so the two answer alike.
    #[tokio::test]
    async fn the_fake_satisfies_the_contract() {
        crate::memory::kinds::load_shipped();
        Box::pin(contract::run_all(|| async { InMemoryMailboxes::new() })).await;
    }

    /// **An empty list of senders finds nothing even when the board cannot be
    /// read**, as the real store answers without reading it (the contract has no
    /// blind store to ask). Paired: a sender asked for on the same blind store is
    /// refused.
    #[tokio::test]
    async fn an_empty_sender_list_needs_no_read_of_the_board() {
        let store = InMemoryMailboxes::new();
        store.blind();
        assert!(store.sent_by(&[]).await.expect("answered").is_empty());
        store
            .sent_by(&["alpha"])
            .await
            .expect_err("the board cannot be read");
    }

    /// **The double refuses an owner it cannot read**, exactly as the store
    /// does.
    ///
    /// The real owner index answers from the entity rows, so a row whose kind
    /// this process cannot read fails the read and the whole lookup fails with
    /// it. The fake holds handles rather than rows and built its screening
    /// candidates from them — inventing a kind for any handle it could not
    /// read, which made a record the store refuses to serve into an ordinary
    /// bot. **A fake that answers where the store refuses passes a test
    /// production fails.**
    #[tokio::test]
    async fn the_fake_refuses_an_owner_it_cannot_read_rather_than_naming_a_kind_for_it() {
        crate::memory::kinds::load_shipped();
        let asking = |boxes: InMemoryMailboxes| async move {
            boxes
                .create_mailbox(
                    &MailboxName("epsilon".into()),
                    &EntityId("bot:epsilon".into()),
                    None,
                )
                .await
        };

        // **The control**: the same call against a roster it CAN read is an
        // ordinary unknown-owner answer, not a failure. Without this half, an
        // assertion that the call fails passes on a fake that fails at
        // everything.
        let known = asking(InMemoryMailboxes::new())
            .await
            .expect("an owner nobody knows is an answer, not a failure");
        assert!(
            matches!(known, Guarded::UnknownOwner { .. }),
            "the fake stopped screening unknown owners: {known:?}",
        );

        let holding_an_unreadable_row = InMemoryMailboxes::new();
        // A handle whose kind nobody declared — what a hand-edited row, or a
        // kind that has since gone from the store, leaves behind.
        holding_an_unreadable_row.know_owner(&EntityId("sofa:gamma".into()));
        let refused = asking(holding_an_unreadable_row)
            .await
            .expect_err("a candidate this process cannot read is a failure, as it is in the store");
        assert!(
            refused.to_string().contains("sofa:gamma"),
            "the failure does not name the record it could not read: {refused}",
        );
    }

    #[test]
    fn a_mailbox_name_has_exactly_one_spelling() {
        for good in ["inbox", "errands", "box-2", "a"] {
            assert!(
                validate_mailbox_name(&MailboxName(good.into())).is_ok(),
                "must accept {good:?}"
            );
        }
        for bad in [
            "",        // empty
            "Inbox",   // uppercase would give one box two spellings
            "in box",  // space
            "in_box",  // underscore is out of the charset
            "-inbox",  // leading separator
            "inbox-",  // trailing separator
            "in`box",  // could close a fence in a card
            "in\nbox", // could forge a machine-block field
        ] {
            assert!(
                validate_mailbox_name(&MailboxName(bad.into())).is_err(),
                "must reject {bad:?}"
            );
        }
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

    /// 🚨 **The same refusal names the same two things.** A mailbox name and a
    /// message id fold their length check into the same boolean as the
    /// charset check, so a name refused purely for being too long is told
    /// nothing past "names are [a-z0-9-]+" — the same guess the sender and
    /// subject refusals used to invite.
    #[test]
    fn a_mailbox_name_past_the_limit_is_told_the_limit_and_the_length_it_sent() {
        assert!(validate_mailbox_name(&MailboxName("a".repeat(64))).is_ok());
        let refused =
            validate_mailbox_name(&MailboxName("a".repeat(65))).expect_err("and it is capped");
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
