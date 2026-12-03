//! Sessions — one mortal instance of a bot, on the record.
//!
//! A **bot** (Memory's ninth kind) is a role: durable, reusable, the same
//! identity next month. A **session is one run of it** — the unit of work, not
//! the unit of connection. It spans MCP connections and survives a disconnect or
//! a device hop, because what makes two connections the same session is the
//! identity that booted them, not the socket underneath.
//!
//! A **bounded context beside Memory and Mailboxes**, with its own store, and
//! the same shape as Mailboxes because it is the same kind of thing: a card is a
//! record, **the column IS the state**, and the terminal states are terminal
//! both ways.
//!
//! Three parts to a session, and they answer different questions:
//!
//! * **focus — what it is working on NOW.** Current truth, rewritten in place.
//!   A later reader asking "what is this session doing" gets one line, not a
//!   history to infer it from.
//! * **the chronology — what happened.** Append-only, oldest first. Only the
//!   most recent entry may be amended, and only in place; everything older is
//!   what it was. A journal that can be rewritten is a journal nobody can trust
//!   as evidence.
//! * **the lifecycle — `active` → `wrapped` | `abandoned`.** `wrapped` is a
//!   session whose story was told; `abandoned` is one that stopped without
//!   telling it. Both are closed — neither takes a write — but only `wrapped`
//!   is the last word. An `abandoned` run reopens, because it published
//!   nothing and because otherwise no interrupted run could ever be wrapped at
//!   all. See [`SessionState::is_final`].
//!
//! **This is user-agnostic software: no user PII, fixtures included.** Bots and
//! entries in tests and examples are openly fictional.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::memory::EntityId;

pub mod history;
pub mod mention;
pub mod role_agent;
pub mod role_keys;
pub mod role_write;
pub mod run_named;

/// A session's id — minted by the store, opaque to the domain. Validated as the
/// same narrow token a message id is, and for the same reason: it selects a card
/// to rewrite, so it never carries a path segment, a quote or a newline.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SessionId(pub String);

impl SessionId {
    /// Borrow the underlying id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A session's **handle** — the address a caller is given and carries back.
///
/// Distinct from [`SessionId`], which is the store's card id, and the two must
/// not be mixed: the card id is the store's key and the trace's anchor; the sid
/// is what an agent holds. This type is here rather than in the MCP layer
/// because a session's handle is part of what a session IS — the store persists
/// it on the card, so the vocabulary has to reach the port.
///
/// **What one looks like is a domain rule; DRAWING one is not.** The charset and
/// the length live here, next to the other validators; the entropy that produces
/// a fresh one lives in the layer that mints, because reading the OS entropy
/// source is I/O and this crate does none.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Sid(pub String);

impl Sid {
    /// Borrow the handle.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// **Which bot a run belongs to**, from the run's public name. A store that
/// reads who first wrote a claim asks it, so a claim another bot wrote can be told
/// from the bot's own ([`crate::memory::Fact::written_by_another`]). `None` is a
/// name no run answers to.
pub trait RunBots: Send + Sync {
    /// The bot the run named `run` is a run of.
    fn bot_of_run(&self, run: &str) -> Option<EntityId>;
}

/// The handle's alphabet — [`crate::handle::ALPHABET`], which every drawn id on
/// every rail comes from. Named here as well because a handle's shape is part
/// of what a session answers to, and a second spelling of the same bytes is how
/// the two drift.
pub use crate::handle::ALPHABET as SID_ALPHABET;

/// How many characters a handle is.
///
/// **Four, not three.** Three would be 32³ = 32,768 — enough for one operator's
/// live sessions, but the space is what makes a handle hard to forge, and a
/// fourth character buys 32× of it for one keystroke. It also keeps the handle
/// space clear of the word a caller may answer the boot's offer with: three
/// characters could mint `new` itself.
pub const SID_LEN: usize = 4;

/// Whether this string has the shape of a handle jojobot mints.
///
/// **Shape only** — a readable handle may still address nothing, and the two are
/// told apart where they are answered, because "you mistyped it" and "that
/// session is gone" send a caller to different places.
pub fn is_readable_sid(sid: &str) -> bool {
    crate::handle::is_drawn(sid, SID_LEN) || is_run_name(sid)
}

/// **How many characters a run's public name is.** The name is minted at the
/// boot and is also the id of the run's record once the run writes, so it is
/// the same length as every other drawn record id.
pub const RUN_LEN: usize = 6;

/// Whether this string has the shape of a run name minted at a boot. A run
/// that began before names were minted keeps its four-character handle as its
/// name, and [`is_readable_sid`] accepts both.
pub fn is_run_name(name: &str) -> bool {
    crate::handle::is_drawn(name, RUN_LEN)
}

/// **Every run key starts with this**, so a caller's value that is a key is
/// told from a name without looking anything up, in the way a wrap code is
/// told by its own prefix.
pub const KEY_PREFIX: &str = "sk-";

/// How many characters follow the prefix on a drawn key: 26 characters of a
/// 32-letter alphabet, 130 bits.
const KEY_DRAWN: usize = 26;

/// **Draw a run key**: the prefix and 26 characters of OS entropy. The key is
/// the run's secret and its only credential; it is never a name.
pub fn mint_key() -> String {
    format!("{KEY_PREFIX}{}", crate::handle::draw(KEY_DRAWN))
}

/// Whether this string has the shape of a run key. Shape only: a well-shaped
/// key may still open nothing.
pub fn is_key(value: &str) -> bool {
    value
        .strip_prefix(KEY_PREFIX)
        .is_some_and(|rest| crate::handle::is_drawn(rest, KEY_DRAWN))
}

/// **The hash a run's key is stored and looked up by**: SHA-256 of the key,
/// written as lowercase hex. No process key goes into it, because a key has to
/// keep working across a restart.
pub fn hash_key(key: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// **What a run's stored key hash says when its key was taken away.** A hash
/// is 64 hex characters, so this word cannot be one. A run that never held a
/// key (a run that began before keys existed) stores no hash at all, which is
/// how it is told from a run whose key was voided.
pub const KEY_VOID: &str = "void";

/// **Why a key stopped opening its run.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum RetiredBy {
    /// Another session resumed the run and was handed a new key.
    Resumed,
    /// The run wrapped, which took its key away.
    Wrapped,
}

impl RetiredBy {
    /// The word the store keeps for this reason.
    pub fn as_token(self) -> &'static str {
        match self {
            RetiredBy::Resumed => "resumed",
            RetiredBy::Wrapped => "wrapped",
        }
    }

    /// The reason a stored word names, or nothing for a word this build did not
    /// write.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "resumed" => Some(RetiredBy::Resumed),
            "wrapped" => Some(RetiredBy::Wrapped),
            _ => None,
        }
    }
}

/// **The key a run held before its newest key**, kept so the sitting that still
/// sends it is told why it stopped opening the run. One per run: the newest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetiredKey {
    /// The hash of the key that stopped opening the run.
    pub hash: String,
    /// When it stopped, on the server's clock.
    pub at: Timestamp,
    /// Why it stopped.
    pub by: RetiredBy,
}

/// **What a run's key history says that its newest hash cannot**, written in
/// the same statement as the hash so a restart finds the two together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyTrail {
    /// The newest key that stopped opening this run, if one did.
    #[serde(default)]
    pub retired: Option<RetiredKey>,
    /// When another sitting last took this run over, by a resume, on the
    /// server's clock. A pick-up writes
    /// no chronology entry, so without this mark the run reads as quiet.
    #[serde(default)]
    pub taken_at: Option<Timestamp>,
    /// **The run that took this run's role over**, when that is why the run was
    /// closed. Written in the act that closes the run, and cleared by any later
    /// key write, which a resume makes. A run closed by the sweep has none.
    #[serde(default)]
    pub displaced_by: Option<Sid>,
}

/// **A run's key as the boot handed it out, for a run with no card yet.** The
/// run's card holds all of this once the run writes; until then this is the
/// only record that the key was ever given, so a restart can bring it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MintedRun {
    /// The run's public name.
    pub name: Sid,
    /// The hash of its key. Never the key.
    pub key_hash: String,
    /// The bot it is one run of.
    pub bot: EntityId,
    /// The zone it stated at the boot, if it stated one.
    pub zone: Option<String>,
    /// The day it stated at the boot, if it stated one.
    pub day: Option<Date>,
    /// When the boot minted it, on the server's clock.
    pub minted_at: Timestamp,
}

/// **How long a note of a minted run is kept when the run never writes.** Seven
/// days is the window in which a run that stopped is still offered back at a
/// boot; a run that never wrote has nothing to offer past it, and a caller that
/// comes back later boots again.
pub const MINTED_NOTE_KEPT: jiff::SignedDuration = jiff::SignedDuration::from_hours(7 * 24);

/// One chronology entry's id — minted by the store (a comment id).
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct EntryId(pub String);

impl EntryId {
    /// Borrow the underlying id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for EntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a session sits. **The column is the state**, exactly as it is for a
/// message — no second field to disagree with it.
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
pub enum SessionState {
    /// Running, or at least never closed.
    Active,
    /// Closed by the bot itself, story told. Terminal.
    Wrapped,
    /// Closed by the sweep: it stopped without telling its story. Terminal, and
    /// deliberately not the same word as `wrapped` — the difference between them
    /// is the whole point of having two.
    Abandoned,
}

impl SessionState {
    /// Every state, in funnel order — which is also the column order on the
    /// board. What reads a board's columns walks this, so a column title that is
    /// no state is never mistaken for one; **an adapter names its own columns**
    /// rather than deriving them here, because the board is that adapter's to
    /// provision and this is the domain.
    pub const ALL: [SessionState; 3] = [
        SessionState::Active,
        SessionState::Wrapped,
        SessionState::Abandoned,
    ];

    /// The wire token — and the column's title on the board.
    pub fn as_token(self) -> &'static str {
        match self {
            SessionState::Active => "active",
            SessionState::Wrapped => "wrapped",
            SessionState::Abandoned => "abandoned",
        }
    }

    /// Parse a state token. Strict, for the reason a message state is: a column
    /// title jojobot doesn't recognize is not a state, and guessing one would
    /// file a session in a lifecycle stage nobody chose.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_token() == token.trim())
    }

    /// Whether this state is an end. **A closed session takes no more entries**,
    /// whichever end it reached — no append, no amend, no focus change, no
    /// second close.
    pub fn is_terminal(self) -> bool {
        !matches!(self, SessionState::Active)
    }

    /// Whether this end is the last word — **the one place the two ends stop
    /// being the same.**
    ///
    /// `wrapped` is final because the run TOLD ITS STORY — not because
    /// wrapping publishes anything (it does not). The asymmetry never really
    /// rested on an audience: a run that said "here is what happened and I am
    /// done" has ended; a run that merely stopped has not.
    ///
    /// `abandoned` told no story, which is the entire content of "it wasn't
    /// wrapped up": a disconnect, a closed laptop, an agent that moved on. So
    /// [`Sessions::reopen`] takes it back to `active` and the record continues
    /// where it stopped. Picking one back up is ordinary rather than recovery.
    ///
    /// **The corollary is why this walk-back has to exist at all.** Without it,
    /// no run that was ever interrupted could ever be wrapped properly — its
    /// story would be lost by construction, permanently, because the only verb
    /// that tells it refuses to run on a closed session. Reopening from
    /// `abandoned` is precisely what lets an interrupted run eventually tell its
    /// story.
    pub fn is_final(self) -> bool {
        matches!(self, SessionState::Wrapped)
    }
}

/// **The window a wrap leaves open for one last change.** A wrap hands back a
/// code; the run it closed stays `wrapped` the whole time, and the code is what
/// lets that run take writes once more. Stored as one text on the session's own
/// record, and absent on every run that never wrapped or whose window ended.
///
/// **Three things end it**: the second wrap, a newer run of the same bot, and the
/// clock. It lasts [`WRAP_WINDOW_HOURS`] from the wrap's own moment
/// ([`Session::wrapped_at`]), however many entries the run writes inside it, so
/// no record of it is stored beyond the entries the run already holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapWindow {
    /// The wrap handed the code back and nobody has used it yet. The run is
    /// closed to writes.
    Offered(String),
    /// The code was used. The run takes writes, and is still `wrapped`.
    Open(String),
}

/// **How many hours after its wrap a run takes writes on a wrap code.** One
/// number, read where the window is judged ([`Session::window_lapsed_at`]).
pub const WRAP_WINDOW_HOURS: i64 = 2;

/// **Every wrap code starts with this**, so a caller's `resume` that is a code
/// is told from a handle without looking anything up, and a spent code is
/// refused in its own words rather than as a handle nobody holds.
pub const WRAP_CODE_PREFIX: &str = "wc-";

/// **A stored window keeps this prefix and then the hash of its code**, never the
/// code. The code is handed back once; a read of the store must not produce one
/// that reopens a run, as a read of the store produces no key.
pub const WRAP_HASH_PREFIX: &str = "wh-";

/// **What a window stores in place of the code it was handed out for**: the
/// prefix and the same hash a key is stored by.
pub fn hash_wrap_code(code: &str) -> String {
    format!("{WRAP_HASH_PREFIX}{}", hash_key(code))
}

/// How many characters follow the prefix on a drawn wrap code.
const WRAP_CODE_DRAWN: usize = 12;

/// **Draw a wrap code**: the prefix and twelve characters of OS entropy. It is
/// server-minted, opaque, and never the sid of the run it reopens.
pub fn mint_wrap_code() -> String {
    format!("{WRAP_CODE_PREFIX}{}", crate::handle::draw(WRAP_CODE_DRAWN))
}

/// Whether a `resume` answer is a wrap code rather than a handle.
pub fn is_wrap_code(answer: &str) -> bool {
    answer.starts_with(WRAP_CODE_PREFIX)
}

impl WrapWindow {
    /// The code this window answers to.
    pub fn code(&self) -> &str {
        match self {
            WrapWindow::Offered(code) | WrapWindow::Open(code) => code,
        }
    }

    /// **Whether this window answers to `code`.** A window stores the hash of
    /// its code. One an older build stored holds the code itself, and answers to
    /// it the same way until it is used and written back hashed. A hash is never
    /// accepted as the code: only a value shaped like a code is compared plain.
    pub fn answers_to(&self, code: &str) -> bool {
        let stored = self.code();
        stored == hash_wrap_code(code)
            || (is_wrap_code(code) && stored.starts_with(WRAP_CODE_PREFIX) && stored == code)
    }

    /// Whether the run takes writes.
    pub fn is_open(&self) -> bool {
        matches!(self, WrapWindow::Open(_))
    }

    /// The text this is stored as: the state, a space, the code.
    pub fn to_stored(&self) -> String {
        match self {
            WrapWindow::Offered(code) => format!("offered {code}"),
            WrapWindow::Open(code) => format!("open {code}"),
        }
    }

    /// Read a stored window back. `None` for text this did not write: a value
    /// that does not parse is no window, never a guess at one.
    pub fn from_stored(stored: &str) -> Option<WrapWindow> {
        let (state, code) = stored.split_once(' ')?;
        if !is_wrap_code(code) && !code.starts_with(WRAP_HASH_PREFIX) {
            return None;
        }
        match state {
            "offered" => Some(WrapWindow::Offered(code.to_string())),
            "open" => Some(WrapWindow::Open(code.to_string())),
            _ => None,
        }
    }
}

impl std::fmt::Display for SessionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_token())
    }
}

/// How long a session may go without a beat before the next boot of its bot
/// sweeps it to `abandoned`.
///
/// **Named, not inlined.** It is a judgement about how long a plausible pause
/// lasts — a session that goes quiet overnight is still that night's work — and
/// a judgement written as a literal at its one call site is one nobody can find
/// to argue with.
///
/// Measured from the newest thing the session has to show for itself: its last
/// entry, or when it started if it never wrote one.
pub const ABANDONED_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// **The last day a run is still working**, from the newest day it states.
///
/// The judgement is [`ABANDONED_AFTER`]'s and it is read off it rather than
/// written again: a session that goes quiet overnight is still that night's
/// work, so a run whose newest stated day is yesterday is live and one older is
/// not. Two constants for one judgement is how they come to disagree.
pub(crate) fn keeps_working_until(last: Date) -> Date {
    last.checked_add(jiff::Span::new().hours(ABANDONED_AFTER.as_hours()))
        .unwrap_or(Date::MAX)
}

/// **The last day a stopped run is still offered back**, on the same rule.
pub(crate) fn still_offered_until(last: Date) -> Date {
    last.checked_add(jiff::Span::new().hours(OFFER_ABANDONED_WITHIN.as_hours()))
        .unwrap_or(Date::MAX)
}

/// How recently a run must have stopped for a boot to **offer** it back.
///
/// **Its own number, deliberately not [`ABANDONED_AFTER`].** They answer
/// different questions — one is "when does an unattended run stop being active",
/// the other is "how long do we keep bringing it up" — and fusing them means
/// changing one silently changes the other.
///
/// A week, from the operator's own session granularity: a run covers a milestone
/// or a few, so a week covers coming back after a weekend and stops offering
/// month-old runs nobody remembers.
///
/// **This bounds attention, never reachability.** A handle a caller still holds
/// addresses its session at any age — resuming an eight-month-old run works
/// perfectly well. The bound governs only what jojobot volunteers unprompted,
/// because an offer nobody wants is noise in front of the one they do.
///
/// Measured from the last beat, like staleness, because that is the only instant
/// the record carries: a card knows when it was last worked in, not when the
/// sweep got round to marking it.
pub const OFFER_ABANDONED_WITHIN: jiff::SignedDuration = jiff::SignedDuration::from_hours(24 * 7);

/// How fresh a claim on a role must be to still count as held, before it is
/// treated as free for the taking.
///
/// **Its own value, deliberately not [`ABANDONED_AFTER`].** The sweep asks
/// "has this run gone quiet for a whole day"; a lease asks "is somebody
/// plausibly still at this right now" — minutes, not a day. Fusing the two
/// would mean a run that is genuinely still working, mid-beat, reads as
/// having lost its lease long before the sweep would ever call it abandoned.
///
/// **45 minutes, not 5.** Nothing releases a role when its holder's session
/// ends on its own (a crash, a lost connection) rather than through an
/// explicit wrap — see the release-on-wrap path for the case where it does.
/// Five minutes meant a dev that merely stopped answering, mid-task, was
/// refused its own role again within minutes of picking the work back up.
pub const LEASE_FRESHNESS: jiff::SignedDuration = jiff::SignedDuration::from_secs(45 * 60);

/// **How long a lease has to be old before a write renews it**: a tenth of
/// [`LEASE_FRESHNESS`], 4 minutes 30 seconds.
///
/// Every write by a holder used to rewrite the claim's moment, so the claim
/// gained one stored write per write, for as long as the role was held. A
/// renewal that moves the expiry by seconds buys nothing, so a write inside
/// this age renews nothing.
///
/// **What it costs, and why it is safe:** the stored moment can trail the
/// holder's last write by less than this. The lease then lapses no sooner than
/// 40 minutes 30 seconds after the last write, instead of 45. A tenth keeps a
/// holder writing every few minutes to about 11 renewals an hour at most, and
/// leaves the lease within a tenth of the one decided for it.
pub const LEASE_RENEWS_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_secs(45 * 60 / 10);

/// **Whether a write at `at` should renew a lease last stamped at
/// `claimed_at`.** No stamp, or a stamp at least [`LEASE_RENEWS_AFTER`] old, is
/// due. A stamp in the future of `at` is not: a clock that stepped back must
/// not rewrite a lease that is still fresh.
pub fn renewal_is_due(claimed_at: Option<Timestamp>, at: Timestamp) -> bool {
    claimed_at.is_none_or(|stamped| at.duration_since(stamped) >= LEASE_RENEWS_AFTER)
}

/// A verdict on a claimed role, decided against a threshold — never handed to
/// the caller as a timestamp to judge for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseVerdict {
    /// Nobody has ever claimed it.
    Free,
    /// Claimed, and the claim is still inside the freshness threshold.
    Held,
    /// Claimed once, but the claim is older than the threshold — claimable.
    Stale,
}

/// Decide the [`LeaseVerdict`] for a role last claimed at `claimed_at`, if
/// ever, as of `now`, against `threshold`.
pub fn lease_verdict(
    claimed_at: Option<Timestamp>,
    now: Timestamp,
    threshold: jiff::SignedDuration,
) -> LeaseVerdict {
    match claimed_at {
        None => LeaseVerdict::Free,
        Some(at) if now.duration_since(at) < threshold => LeaseVerdict::Held,
        Some(_) => LeaseVerdict::Stale,
    }
}

/// **What a write to a role's own fields is, when it is not a claim.**
///
/// A renewal and a release both name the holder they act for, and the store
/// applies them ONLY WHILE that sid still holds the role. A claim may take a
/// role nobody holds, so a renewal that was decided as a claim would lease
/// the role again to a session whose release landed an instant earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleMoveKind {
    /// Keeps the holder's lease fresh: writes the holder and a new moment.
    Renew,
    /// Gives the role up: clears the holder and its agent, and writes a moment
    /// that reads as stale.
    Release,
}

/// **A renewal or a release, naming whose it is.** Set only by this crate's
/// own code, never by a caller of a verb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleMove {
    /// Which of the two this is.
    pub kind: RoleMoveKind,
    /// The role it acts on.
    pub role: String,
    /// The session id it acts for.
    pub claimant: String,
}

/// One claim's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseClaim {
    /// The claimant now holds the role.
    Taken,
    /// A second claimant, told no while the lease is fresh — and told who
    /// holds it and until when the hold goes stale on its own.
    Refused {
        /// Who holds it.
        holder: String,
        /// When the hold goes stale, absent a renewal.
        until: Timestamp,
    },
}

/// Decide whether `claimant` may take a role currently held by
/// `current_holder` (if any), last claimed at `claimed_at` (if ever).
///
/// **The same claimant renewing is never refused.** A lease is a claim
/// against everyone else, not a lock its own holder must fight its way back
/// into — [`LeaseClaim::Refused`] only ever names somebody else.
pub fn claim_role(
    claimant: &str,
    current_holder: Option<&str>,
    claimed_at: Option<Timestamp>,
    now: Timestamp,
    threshold: jiff::SignedDuration,
) -> LeaseClaim {
    match (current_holder, claimed_at) {
        (Some(holder), Some(at))
            if holder != claimant
                && lease_verdict(Some(at), now, threshold) == LeaseVerdict::Held =>
        {
            LeaseClaim::Refused {
                holder: holder.to_string(),
                until: at + threshold,
            }
        }
        _ => LeaseClaim::Taken,
    }
}

/// **The key a role object holds its current claimant under.** The role is its
/// own object, a child of the bot that holds it, so the key carries no role name:
/// the object is the role.
pub const ROLE_HOLDER: &str = "holder";

/// **The key a role object holds the moment of its last claim under.** A release
/// keeps it and writes the epoch.
pub const ROLE_CLAIMED_AT: &str = "claimed_at";

/// **What a role's lease says right now.**
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleState {
    /// The session id that holds the role, if any session does.
    pub holder: Option<String>,
    /// When the role was last claimed or renewed, if it ever was.
    pub claimed_at: Option<Timestamp>,
}

/// **A role's last renewal as its heartbeat home keeps it**: the moment the holder
/// renewed at, and when the home was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseRenewal {
    /// The key the row is filed under, which names the role's object. After a merge only
    /// the key tells a row of the folded role from the survivor's own.
    pub key: crate::memory::EntityId,
    /// The renewed `claimed_at`.
    pub moment: String,
    /// When the store kept it.
    pub kept_at: Timestamp,
    /// When the renewal changed the role: the moment the store kept it.
    pub changed_at: Option<Timestamp>,
}

/// **The fields of a thing with its renewal laid over `claimed_at`**, when the
/// renewal is the newer write. A renewal is a write of the moment kept off the log,
/// so it is ordered against the write that holds the moment by when each was
/// kept, and the newest wins: a claim or a release made after the renewal is the
/// moment, whatever thing it landed on. **A tie goes to the write in the log.**
/// `ages` is each key's holding write's moment (see
/// [`crate::memory::folded_ages`]), and a write that was never stamped is older
/// than any renewal. The one rule the store, the fake and the State share.
pub fn with_the_renewal_laid_over(
    mut fields: std::collections::BTreeMap<String, String>,
    ages: &std::collections::BTreeMap<String, Timestamp>,
    renewal: Option<(&str, Timestamp)>,
) -> std::collections::BTreeMap<String, String> {
    if fields.contains_key(ROLE_CLAIMED_AT)
        && let Some((moment, kept_at)) = renewal
        && ages
            .get(ROLE_CLAIMED_AT)
            .is_none_or(|written| kept_at > *written)
    {
        fields.insert(ROLE_CLAIMED_AT.to_string(), moment.to_string());
    }
    fields
}

/// **A role's state, read off the role object.**
///
/// `child` is the role object's folded fields, `None` when no such object
/// exists yet. **A role object that carries a claim moment is the whole truth**,
/// with or without a holder: a release clears the holder and keeps the moment. A
/// role object with no moment says nothing about the lease, and so does no
/// object.
pub fn role_state(child: Option<&std::collections::BTreeMap<String, String>>) -> RoleState {
    match child {
        Some(child) if child.contains_key(ROLE_CLAIMED_AT) => RoleState {
            holder: child.get(ROLE_HOLDER).cloned(),
            claimed_at: child.get(ROLE_CLAIMED_AT).and_then(|s| s.parse().ok()),
        },
        _ => RoleState::default(),
    }
}

/// **What a write to a role object's own fields says about a claim.** `None`
/// when it names no holder and a moment that reads as one: a write of anything
/// else on a role object is not this write's business.
pub fn role_claim_in(
    fields: &std::collections::BTreeMap<String, String>,
) -> Option<(String, Timestamp)> {
    let claimant = fields.get(ROLE_HOLDER)?.clone();
    let now: Timestamp = fields.get(ROLE_CLAIMED_AT)?.parse().ok()?;
    Some((claimant, now))
}

/// The id charset, `[a-z0-9-]` — the mailbox context's, for the same reasons.
fn is_id_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// Validate a session id arriving from a client.
pub fn validate_session_id(id: &SessionId) -> Result<(), SessionError> {
    let i = id.as_str();
    let ok = !i.is_empty() && i.len() <= 64 && i.bytes().all(is_id_byte);
    if ok {
        Ok(())
    } else {
        Err(SessionError::InvalidId(i.to_string()))
    }
}

/// Validate one chronology entry. Multi-line is ordinary — an entry is prose —
/// so only emptiness is refused, exactly as a message body is.
///
/// **The journal discipline is not enforced here.** "High-level beats, never a
/// firehose" is taught in the orientation a session reads, because it is a
/// judgement about what is worth recording and no length check can make it: a
/// two-line entry can be noise and a paragraph can be the one thing that
/// mattered.
pub fn validate_entry(entry: &str) -> Result<(), SessionError> {
    if entry.trim().is_empty() {
        return Err(SessionError::InvalidEntry("an entry is empty".into()));
    }
    Ok(())
}

/// Validate a focus line — what the session is working on now. One plain line:
/// it rides in the card's description above the machine block, and it is meant
/// to be read at a glance.
pub fn validate_focus(focus: &str) -> Result<(), SessionError> {
    let f = focus.trim();
    if f.is_empty() {
        return Err(SessionError::InvalidEntry("a focus is empty".into()));
    }
    if f.contains('\n') || f.contains('\r') || f.contains('`') || f.chars().any(char::is_control) {
        return Err(SessionError::InvalidEntry(
            "a focus must be one plain line (no newline, no backtick)".into(),
        ));
    }
    if f.chars().count() > 200 {
        return Err(SessionError::InvalidEntry(format!(
            "a focus may be 200 characters and this one is {}",
            f.chars().count()
        )));
    }
    Ok(())
}

/// Normalize an entry the way a message body is normalized: edge whitespace is
/// not significant and no store preserves it, and CRLF becomes `\n` so a
/// line-reconstructing store and a byte-preserving one give one answer.
pub fn normalize_entry(entry: &str) -> String {
    let mut entry = entry.to_string();
    while entry.contains("\r\n") {
        entry = entry.replace("\r\n", "\n");
    }
    entry.trim().to_string()
}

/// One entry in a session's chronology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JournalEntry {
    /// The store-minted id — what an amend targets.
    pub id: EntryId,
    /// When it was recorded.
    pub at: Timestamp,
    /// **The day the caller says this beat happened on**, when the run stated
    /// one. `at` is when the store took it in; this is the day it belongs to in
    /// the caller's own frame, and they are different questions for any run
    /// that is not happening now — a session catching up on last week, or one
    /// acting out months in minutes.
    ///
    /// `None` is a beat from a run that stated no day, and the sweep answers
    /// those on the clock exactly as it always did.
    #[serde(default)]
    pub on: Option<Date>,
    /// The entry itself.
    pub text: String,
    /// When this entry was last rewritten, for one that has been.
    ///
    /// **`at` is when it happened; this is when it was last touched.** They are
    /// different questions and a beat needs both: `at` keeps the chronology in
    /// the order things occurred, and a tally corrected an hour later must not
    /// jump to the end of the record — while the sweep, which asks whether this
    /// session is still working, has to see that hour.
    ///
    /// Without it a session that had already used every verb class once went
    /// quiet as far as the sweep was concerned: each further call amended an
    /// existing beat, no instant moved, and a session working steadily became
    /// sweepable while it worked.
    #[serde(default)]
    pub touched: Option<Timestamp>,
    /// The verb class this beat summarizes, for an entry jojobot wrote itself;
    /// `None` for one the session wrote.
    ///
    /// **Marked apart on purpose.** A reader weighing a chronology has to be
    /// able to tell "the session said it was doing this" from "jojobot noticed
    /// it doing this" — the first is testimony about intent, the second is a
    /// record of calls. Collapsing them would make a machine's tally read as a
    /// session's account of itself.
    #[serde(default)]
    pub beat: Option<String>,
    /// **The run's own focus, exactly as it stood when this entry closed the
    /// session** — `wrap_session`'s own field, and nothing else ever sets it.
    ///
    /// It used to be glued onto the front of the story as text; a focus is a
    /// machine label set as a side effect of several verbs, so a story that
    /// opened on one read as a fragment to a reader with no context. The
    /// story is the text exactly as written now, and this carries what the
    /// run was doing beside it, never inside it.
    #[serde(default)]
    pub closing_focus: Option<String>,
    /// **Whether a wrap closed the run with this entry.** `wrap_session`'s own
    /// mark, and nothing else sets it. It is a mark of its own because
    /// [`JournalEntry::closing_focus`] cannot be it: that field is empty on a
    /// closing entry whenever the run had no focus, or a focus the story
    /// repeats. A run reopened for one last change takes entries after its
    /// closing one, so the newest entry is not the story, and this is how the
    /// story is found. `false` on every entry written before the mark existed.
    #[serde(default)]
    pub closing: bool,
}

impl JournalEntry {
    /// Whether jojobot wrote this entry rather than the session.
    pub fn is_auto(&self) -> bool {
        self.beat.is_some()
    }
}

/// An entry about to be appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// The entry text.
    pub text: String,
    /// When — passed in rather than read off a clock, so the domain stays
    /// deterministic.
    pub at: Timestamp,
    /// The verb class, for an automatic beat; `None` for a session's own entry.
    pub beat: Option<String>,
    /// **The day the caller's run says this happened on**, or nothing when the
    /// run stated none. Passed in for the reason `at` is: the domain reads no
    /// clock and invents no frame.
    pub on: Option<Date>,
    /// **The run's own focus, when this entry is closing the session.**
    /// `None` for every ordinary entry — only `wrap_session` ever sets it, via
    /// [`NewEntry::closing`].
    pub closing_focus: Option<String>,
    /// **Whether this entry closes the session** — see
    /// [`JournalEntry::closing`]. Set by [`NewEntry::closing`] and by nothing
    /// else.
    pub closing: bool,
}

impl NewEntry {
    /// An entry the session wrote.
    pub fn manual(text: impl Into<String>, at: Timestamp, on: Option<Date>) -> Self {
        NewEntry {
            text: text.into(),
            at,
            on,
            beat: None,
            closing_focus: None,
            closing: false,
        }
    }

    /// A beat jojobot wrote about a verb class.
    pub fn beat(
        class: impl Into<String>,
        text: impl Into<String>,
        at: Timestamp,
        on: Option<Date>,
    ) -> Self {
        NewEntry {
            text: text.into(),
            at,
            on,
            beat: Some(class.into()),
            closing_focus: None,
            closing: false,
        }
    }

    /// **Mark this entry as the one closing the session**, carrying the run's
    /// own focus at that moment. `None` when the run had none, which adds no
    /// field rather than an empty one. **The entry is marked closing either
    /// way**: the mark is what finds the story, and the focus is only a label.
    #[must_use]
    pub fn closing(mut self, focus: Option<String>) -> Self {
        self.closing_focus = focus;
        self.closing = true;
        self
    }
}

/// **The moment a run that was never handed its charter is held to have been
/// told it**: before every rewrite there can be. It is a value of its own, apart
/// from the `None` of a card written before the column existed, because the two
/// mean different things: a run of an older build is compared from its start, and
/// a run never told is news-bearing for every rewrite by another identity.
pub const NEVER_TOLD: Timestamp = Timestamp::UNIX_EPOCH;

/// **A moment a run was handed its charter, as a reader is told it.** The stored
/// moment of a run never handed its charter is [`NEVER_TOLD`], an instant in 1970
/// that no run lived. A reader gets the words *never told* for it, and every other
/// moment as it was kept. This is the one place that translation is made.
pub fn told_in_words(stored: &str) -> String {
    match stored.parse::<Timestamp>() {
        Ok(moment) if moment == NEVER_TOLD => "never told".to_string(),
        _ => stored.to_string(),
    }
}

/// **When a run began and what state it is in**, and nothing a call count or a
/// served total could change: the answer of [`Sessions::run_starts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStart {
    /// When it began.
    pub started_at: Timestamp,
    /// Which column it sits in.
    pub state: SessionState,
    /// Whether the row could be read whole; a run that could not has no moment to
    /// count.
    pub readable: bool,
}

/// **The compactions a run reported, oldest first**, read off the changes kept
/// beside it: a `served_reset` change holding the total it set back and the
/// moment it was recorded. A change with neither is not a compaction this
/// build can place, so it is not one. The one reading every caller shares, so
/// the usage weeks, the run totals and a run's summary cannot come to disagree
/// about what a compaction is.
///
/// **Each compaction also carries the day the run was in when it was reported**,
/// the day a served total is counted on: the day the run stated when it began,
/// moved by each change of that day before the compaction. A run that states no
/// day has none, and its compactions are counted on the day they were recorded.
/// `changes` is oldest first.
pub fn resets_of(
    changes: &[history::SessionChange],
    started_on: Option<Date>,
) -> Vec<crate::usage::Reset> {
    let mut day = started_on;
    let mut resets = Vec::new();
    for change in changes {
        match change.changed {
            Some(history::ChangeKind::StatedDay) => {
                day = change.value.as_deref().and_then(|text| text.parse().ok());
            }
            Some(history::ChangeKind::ServedReset) => {
                if let (Some(total), Some(at)) = (
                    change.value.as_deref().and_then(|text| text.parse().ok()),
                    change.written_at,
                ) {
                    resets.push(crate::usage::Reset { total, at, day });
                }
            }
            _ => {}
        }
    }
    resets
}

/// Why a session operation failed. Adapters map their transport/parse errors
/// into these; the domain and the MCP layer speak only this vocabulary.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The commit may have landed, but no result can be reconstructed.
    #[error("{}", crate::request::INDETERMINATE_WRITE)]
    Indeterminate,
    /// The session id is not a well-formed token.
    #[error("invalid session id '{0}': ids are [a-z0-9-]+")]
    InvalidId(String),
    /// The entry or focus is malformed for storage.
    #[error("invalid entry: {0}")]
    InvalidEntry(String),
    /// The addressed session doesn't exist. Never created, never guessed at.
    #[error("no session '{attempted}': no bot's sessions carry a run with that id")]
    UnknownSession {
        /// The id that missed.
        attempted: String,
    },
    /// **The closed-session rule.** The session takes no more entries and cannot
    /// be closed again. Its own variant, because it is the answer a caller most
    /// needs told apart from "no such session": the id is real, the record is
    /// right there and readable, and the only thing that is over is writing to
    /// it.
    ///
    /// Also what [`Sessions::reopen`] returns for a `wrapped` session — the one
    /// end that is the last word. The message stays true of both states by
    /// saying only what closed means for writes; which end this is, and whether
    /// it can be picked back up, is `state`, and the layer talking to a caller
    /// is where that difference gets spelled out.
    #[error(
        "session '{attempted}' is {state} — closed, so it takes no entry, no amend and no focus \
         change. Its chronology is the account of what happened. A wrapped session is the \
         last word; an abandoned one can be picked back up by resuming it"
    )]
    Closed {
        /// The id that was addressed.
        attempted: String,
        /// Which end it reached.
        state: SessionState,
        /// The run that took this run's role over, when that closed it.
        displaced_by: Option<Sid>,
    },
    /// A wrap window was set on a run that is not `wrapped`. Only a wrapped run
    /// has one.
    #[error("session '{attempted}' is {state}, so it has no wrap window: only a wrapped run does")]
    NotWrapped {
        /// The id that was addressed.
        attempted: String,
        /// The state it is in.
        state: SessionState,
    },
    /// An amend that had nothing to amend. Refused rather than turned into an
    /// append: a caller who meant to correct a beat and silently wrote a new one
    /// has a chronology saying something they did not mean.
    #[error(
        "session '{attempted}' has no entry of its own yet, so there is no most-recent one to \
         amend — journal it instead. Only an entry the session wrote can be amended, \
         never a line jojobot wrote about its calls"
    )]
    NoEntries {
        /// The id that was addressed.
        attempted: String,
    },
    /// An out-of-order amend reached for an entry the session wrote itself.
    /// Only jojobot's own beats may be rewritten where they sit; a session's
    /// account of what it was doing is append-only, and the newest entry is the
    /// only one [`Sessions::amend_last`] will touch.
    #[error(
        "entry '{attempted}' on session '{session}' is not an automatic beat — it is what the \
         session itself recorded, and those are append-only. Only the session's newest own \
         entry can be amended, through amend_journal"
    )]
    NotABeat {
        /// The entry that was addressed.
        attempted: String,
        /// The session it is on.
        session: String,
    },
    /// The underlying store failed.
    #[error("store error: {0}")]
    Store(String),
    /// **The store answered and what it holds cannot be read.** A stored moment,
    /// day or state that does not parse: damage a person repairs, which sending
    /// the same call again meets again. Told apart from [`SessionError::Store`], a
    /// store that could not be reached, which a retry can outlast. The words name
    /// the field and never carry the damaged cell.
    #[error("a run's stored record cannot be read: {what}")]
    Unreadable {
        /// Which field of the record, and why it does not read.
        what: String,
    },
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
    /// the escalate-to-a-person failure [`SessionError::Store`] is.
    #[error(
        "this write collided with another that landed the same instant; nothing was written \
         here — the store is working, and retrying the same call is the right response to a \
         transient conflict rather than a mistake in what was sent"
    )]
    Conflict,
    /// **A mention this process cannot tell from an ordinary word**, because
    /// it has loaded no kinds at all. The same failure
    /// [`crate::memory::MemoryError::KindsNeverLoaded`] names on the memory
    /// rail, carried here because a session's focus and its chronology hold
    /// mentions on the same terms a claim's words do.
    #[error("{}", crate::memory::kinds::NotAKind::SetNeverLoaded)]
    KindsNeverLoaded,
}

/// **A charter rewritten by another identity**: who, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharterChange {
    /// The identity that rewrote the charter.
    pub by: EntityId,
    /// The moment of the rewrite, on the server's clock.
    pub at: Timestamp,
}

/// A running tally of one verb class, as one chronology entry.
///
/// **jojobot's own account of what a session did**, kept apart from what the
/// session said about itself: one beat per class per session, its count and its
/// examples corrected in place as the class repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beat {
    /// The entry the tally lives in.
    pub entry: EntryId,
    /// How many calls of this class this session has made.
    pub count: usize,
    /// The first few things it named, so the beat says what it touched and not
    /// only how often. Capped — a beat is a beat, not a log.
    pub examples: Vec<String>,
}

/// How many examples a beat carries before it stops naming them.
pub const BEAT_EXAMPLES: usize = 5;

/// Every verb class jojobot beats, and the phrase its tally is written with.
///
/// **One table, because the phrase is half the parse.** A beat is rendered from
/// it and read back through it, so a class whose phrase lived only at its call
/// site would render fine and come back unparseable on the next reconnect.
///
/// **Writes only.** A read is attributed and never journalled, so no read verb
/// appears here.
pub const BEAT_CLASSES: &[(&str, &str)] = &[
    ("add_entity", "brought entities into being"),
    ("update_entity", "edited entities"),
    ("capture", "captured facts about"),
    ("put_document", "put markdown onto"),
    ("update_fact", "edited facts"),
    ("set_charter", "wrote charters for"),
    ("post_message", "posted to mailboxes"),
    ("mark_processed", "retired messages"),
    ("quarantine", "quarantined messages"),
    ("rename_entity", "renamed entities"),
    ("retract", "took back records"),
    ("merge_entities", "merged entities"),
    ("archive_entity", "archived entities"),
];

/// A running tally, as one line of chronology.
///
/// **One shape, always, including at a count of one** — because this line is
/// where the tally LIVES. A session outlives the connections that write to it,
/// so a resumed session's counts are read back out of the entries by
/// [`parse_beat`], and a rendering that dropped the count for the first
/// occurrence would make the two disagree the moment somebody reconnects.
pub fn beat_text(phrase: &str, beat: &Beat) -> String {
    let mut named = beat.examples.join(", ");
    // Said out loud when the examples stop naming everything, so the line does
    // not read as a complete list that happens to be short.
    if beat.examples.len() < beat.count {
        named.push_str(", …");
    }
    format!("{phrase}: {named} ({})", beat.count)
}

/// Read a tally back out of the line it was rendered as — the inverse of
/// [`beat_text`], and the reason a resumed session keeps counting rather than
/// starting over.
///
/// `None` for a line this did not write: a beat whose text a person edited by
/// hand is left exactly as they left it, and the class starts a fresh tally
/// rather than jojobot rewriting their words into its own format.
pub fn parse_beat(phrase: &str, entry: &JournalEntry) -> Option<Beat> {
    let rest = entry.text.strip_prefix(phrase)?.strip_prefix(": ")?;
    let (named, count) = rest.rsplit_once(" (")?;
    let count: usize = count.strip_suffix(')')?.parse().ok()?;
    let examples: Vec<String> = named
        .trim_end_matches(", …")
        .split(", ")
        .filter(|e| !e.is_empty())
        .map(str::to_string)
        .collect();
    Some(Beat {
        entry: entry.id.clone(),
        count,
        examples,
    })
}

/// The tally this session already has, read off its chronology — what makes the
/// one-beat-per-class rule belong to the SESSION rather than to whichever
/// connection happens to be holding it.
pub fn beats_of(entries: &[JournalEntry]) -> std::collections::HashMap<&'static str, Beat> {
    let mut found = std::collections::HashMap::new();
    for entry in entries {
        let Some(class) = entry.beat.as_deref() else {
            continue;
        };
        let Some((class, phrase)) = BEAT_CLASSES.iter().find(|(known, _)| *known == class) else {
            continue;
        };
        if let Some(beat) = parse_beat(phrase, entry) {
            found.insert(*class, beat);
        }
    }
    found
}

/// **The key a run's start day rides under** on the projected run. The walk
/// places a run by it when a read asks what was near a day, because a run holds
/// no claim for any clock to read.
pub const STARTED_ON: &str = "started_on";

mod projection;
pub use projection::{
    COMPACTIONS, SERVED_LIFETIME, SERVED_SINCE_COMPACTION, projected, projected_summary,
    served_on_keys,
};

#[cfg(test)]
mod reset_day_tests;

#[cfg(test)]
mod projection_tests {
    use super::*;
    use crate::memory::EntityKind;

    /// **A run projects into an object the query can select, owned by its bot.**
    ///
    /// ⭐ **This is the whole of what a session lacked.** Every axis the query
    /// has works on it once it has a handle: the kind selects it, the owner
    /// keeps it private, the parent is the walk to the bot, and the chronology
    /// is its prose.
    ///
    /// **The owner is the property and not a field**, asserted here because a
    /// caller can write a key called `owner` on anything, and visibility read
    /// out of the fields would be visibility a caller controls.
    #[test]
    fn a_run_projects_as_an_object_its_own_bot_owns() {
        let bot = EntityId("bot:gamma".into());
        let session = crate::log::sessions::Run {
            run: crate::log::RunId("contract-gamma-run".into()),
            id: crate::log::SessionCardId("contract-gamma-run".into()),
            sid: None,
            bot: crate::log::ObjectId("o-gamma".into()),
            agent: None,
            focus: "reading the roster gate".to_string(),
            started_at: "2026-07-24T09:00:00Z".parse().expect("a timestamp"),
            state: SessionState::Active,
            timezone: None,
            started_on: None,
            stated_day: None,
            served_chars: 0,
            window: crate::log::sessions::Window::Closed,
            charter_told_at: None,
            key_trail: crate::log::sessions::KeyTrail {
                retired: None,
                taken_at: None,
                displaced_by: None,
            },
            entries: vec![
                JournalEntry {
                    id: EntryId("e1".into()),
                    at: "2026-07-24T09:05:00Z".parse().expect("a timestamp"),
                    on: None,
                    text: "set out to read the gate".to_string(),
                    touched: None,
                    beat: None,
                    closing_focus: None,
                    closing: false,
                },
                JournalEntry {
                    id: EntryId("e2".into()),
                    at: "2026-07-24T09:30:00Z".parse().expect("a timestamp"),
                    on: None,
                    text: "found the scan reads handles only".to_string(),
                    touched: None,
                    beat: None,
                    closing_focus: None,
                    closing: false,
                },
            ],
        };

        let doc = projected(&session, &bot);
        let entity = doc.entity.as_ref().expect("a run is an object");

        assert_eq!(entity.id, EntityId("session:contract-gamma-run".into()));
        assert_eq!(entity.kind, EntityKind::SESSION);
        assert_eq!(
            doc.owner.as_ref(),
            Some(&bot),
            "the run is its bot's, and the owner is a property of the document",
        );
        assert_eq!(
            entity.parent.as_ref(),
            Some(&bot),
            "…and the tree is the walk from a bot to its runs",
        );
        assert!(
            !doc.fields.contains_key("owner"),
            "the owner must not be a field, or a caller could write one and change who reads",
        );
        assert_eq!(doc.fields.get("beats").map(String::as_str), Some("2"));
        assert!(
            doc.prose.contains("set out to read the gate")
                && doc.prose.contains("found the scan reads handles only"),
            "the chronology is the run's prose, whole and in order: {}",
            doc.prose,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The renewal age is a fraction of the lease, so the lease keeps most
    /// of its length after the last write.** Read off both constants, so a
    /// change to the lease moves the age with it.
    #[test]
    fn the_renewal_age_leaves_most_of_the_lease_after_the_last_write() {
        assert!(LEASE_RENEWS_AFTER.as_secs() > 0);
        assert_eq!(
            LEASE_RENEWS_AFTER.as_secs() * 10,
            LEASE_FRESHNESS.as_secs(),
            "the renewal age is a tenth of the lease"
        );
    }

    /// **A key is told from a name by its shape alone, and the hash it is stored
    /// by is pinned by its literal.** A key is the prefix and 26 drawn
    /// characters; a name is 6 drawn characters (or the 4 an older build
    /// minted). Neither is the other. The stored hash is SHA-256 in lowercase
    /// hex with no process key, because a key has to keep working across a
    /// restart: nothing outside this process declares that, and a record
    /// written under another digest could not fail a test.
    #[test]
    fn a_key_is_told_from_a_name_and_its_hash_is_pinned() {
        let key = mint_key();
        assert!(is_key(&key), "{key}");
        assert_eq!(key.len(), 3 + 26, "the prefix and 26 drawn characters");
        assert!(key.starts_with("sk-"));
        assert_ne!(key, mint_key(), "two keys are never the same");
        assert!(!is_run_name(&key) && !is_key("k3m9qz") && !is_key("jm7z"));
        assert!(is_run_name("k3m9qz") && !is_run_name(&key));
        assert!(!is_key(&format!("{key}x")), "a longer value is not a key");
        assert!(!is_key(&key.to_uppercase()), "a key is not corrected");

        assert_eq!(
            hash_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash_key(&key), hash_key(&key), "the hash is deterministic");
        assert!(
            KEY_VOID.len() != 64 && !KEY_VOID.bytes().all(|b| b.is_ascii_hexdigit()),
            "the void sentinel cannot be a hash"
        );
    }

    /// **Every phrase, written out as a literal.**
    ///
    /// 🚨 **The case above cannot hold these.** It takes the phrase from
    /// [`BEAT_CLASSES`], renders with it and parses with it, so it compares the
    /// table against itself and stays green under any rename. It proves render
    /// and parse are inverses. It proves nothing about the VALUE.
    ///
    /// ⚠️ **And the value is stored text.** A tally is written into a chronology
    /// entry and read back out of one by [`beats_of`] on every reconnect. Rename
    /// a phrase and every line already written under the old one stops parsing:
    /// the class opens a fresh tally, the count restarts at one, and the session
    /// carries two tally lines for one class. **Nothing inside the process can
    /// see that happen** — the store accepts the new spelling, and only records
    /// written before the change disagree.
    ///
    /// So the spelling is pinned here, where a rename has to move a literal.
    /// **A class removed or added moves it too, and that is the case working**:
    /// the table is what the store holds, so a change to it is a decision, not
    /// an edit.
    #[test]
    fn every_stored_phrase_is_pinned_by_its_own_literal() {
        assert_eq!(
            BEAT_CLASSES,
            [
                ("add_entity", "brought entities into being"),
                ("update_entity", "edited entities"),
                ("capture", "captured facts about"),
                ("put_document", "put markdown onto"),
                ("update_fact", "edited facts"),
                ("set_charter", "wrote charters for"),
                ("post_message", "posted to mailboxes"),
                ("mark_processed", "retired messages"),
                ("quarantine", "quarantined messages"),
                ("rename_entity", "renamed entities"),
                ("retract", "took back records"),
                ("merge_entities", "merged entities"),
                ("archive_entity", "archived entities"),
            ],
            "a phrase here is the spelling of text the store already holds, so a \
             change to this table orphans every tally line written under the old one",
        );
    }

    /// **The marker for a run never handed its charter is served as words, and
    /// every real moment is served as it was kept.** Both halves in one case: a
    /// translation of everything, or of nothing, fails one of them.
    #[test]
    fn a_run_never_handed_its_charter_is_told_in_words_and_a_real_moment_is_not() {
        assert_eq!(told_in_words(&NEVER_TOLD.to_string()), "never told");
        let real = Timestamp::from_second(1_790_000_000).expect("a valid instant");
        assert_eq!(told_in_words(&real.to_string()), real.to_string());
        assert_eq!(
            told_in_words("not a moment"),
            "not a moment",
            "a stored value that is no moment is served as kept"
        );
    }

    #[test]
    fn the_three_states_round_trip_and_the_set_is_closed() {
        for state in SessionState::ALL {
            assert_eq!(SessionState::from_token(state.as_token()), Some(state));
        }
        assert_eq!(SessionState::ALL.len(), 3, "three columns, no more");
        for unknown in ["done", "Active", "", "open", "closed"] {
            assert_eq!(
                SessionState::from_token(unknown),
                None,
                "{unknown:?} is no state"
            );
        }
        // The funnel order is the column order a board carries, in the order it
        // carries them — each adapter names its own, so this is what they are
        // named after rather than what walks them.
        assert_eq!(
            SessionState::ALL.map(|s| s.as_token()),
            ["active", "wrapped", "abandoned"]
        );
    }

    /// Both ends are ends. `wrapped` and `abandoned` differ in what they say
    /// about the session, never in whether it is over.
    #[test]
    fn only_active_is_not_terminal() {
        assert!(!SessionState::Active.is_terminal());
        assert!(SessionState::Wrapped.is_terminal());
        assert!(SessionState::Abandoned.is_terminal());
    }

    #[test]
    fn a_session_id_is_a_narrow_token() {
        assert!(validate_session_id(&SessionId("4212".into())).is_ok());
        for bad in ["", "../42", "4 2", "42;drop", "4\n2"] {
            assert!(
                validate_session_id(&SessionId(bad.into())).is_err(),
                "must reject {bad:?}"
            );
        }
    }

    /// An entry is prose; a focus is one line, because it rides above the
    /// machine block and is meant to be read at a glance.
    #[test]
    fn an_entry_is_prose_and_a_focus_is_one_line() {
        assert!(validate_entry("read the task, started the domain module").is_ok());
        assert!(validate_entry("two\n\nparagraphs").is_ok());
        assert!(validate_entry("   ").is_err());

        assert!(validate_focus("building the session context").is_ok());
        for bad in ["", "  ", "two\nlines", "carriage\rreturn", "back`tick"] {
            assert!(
                validate_focus(bad).is_err(),
                "must refuse the focus {bad:?}"
            );
        }
        assert!(validate_focus(&"x".repeat(200)).is_ok());
        let refused = validate_focus(&"x".repeat(201)).expect_err("and it is capped");
        let said = refused.to_string();
        assert!(
            said.contains("200"),
            "the refusal must name the limit a caller has to write under: {said}"
        );
    }

    /// **The glyphs a reader confuses are not in the alphabet**, and everything
    /// in it is something the card's id type accepts — a handle jojobot cannot
    /// store is a handle jojobot cannot hand out.
    #[test]
    fn the_handle_alphabet_excludes_the_confusable_glyphs() {
        assert_eq!(
            SID_ALPHABET.len(),
            32,
            "Crockford's base32, minus nothing else"
        );
        for confusable in [b'i', b'l', b'o', b'u'] {
            assert!(
                !SID_ALPHABET.contains(&confusable),
                "{} reads as another glyph and must not be mintable",
                confusable as char
            );
        }
        let whole = String::from_utf8(SID_ALPHABET.to_vec()).expect("ascii");
        assert!(
            validate_session_id(&SessionId(whole.clone())).is_ok(),
            "every symbol must be a legal session id byte: {whole}"
        );
    }

    /// **A window answers to the code it was made for, whether it stores the
    /// hash or, from an older build, the code itself.** A stored hash is not a
    /// code: sent as one it opens nothing, and a window never answers to a code
    /// of another window.
    #[test]
    fn a_window_answers_to_its_code_stored_hashed_or_plain_and_to_nothing_else() {
        let code = mint_wrap_code();
        let other = mint_wrap_code();
        let hashed = WrapWindow::Offered(hash_wrap_code(&code));
        let plain = WrapWindow::Offered(code.clone());
        for window in [&hashed, &plain] {
            assert!(window.answers_to(&code), "{window:?}");
            assert!(!window.answers_to(&other), "{window:?}");
        }
        assert!(
            !hashed.answers_to(&hash_wrap_code(&code)),
            "a stored hash was accepted as the code"
        );
        // Both shapes survive being stored and read back.
        for window in [&hashed, &plain] {
            assert_eq!(
                WrapWindow::from_stored(&window.to_stored()).as_ref(),
                Some(window)
            );
        }
    }

    /// Shape is checked, and a near-miss is refused rather than repaired:
    /// correcting `1` to `l` is guessing which session somebody meant.
    #[test]
    fn an_unreadable_handle_is_refused_rather_than_corrected() {
        assert!(is_readable_sid("k3f9"));
        for bad in [
            "", "k3f", "k3f9a", "k3fo", "k3fi", "k3fl", "k3fu", "K3F9", "k3f-", "k3f ",
        ] {
            assert!(!is_readable_sid(bad), "{bad:?} must not read as a handle");
        }
    }

    /// An automatic beat is marked apart from a session's own words, so a
    /// reader can tell an account of intent from a tally of calls.
    #[test]
    fn an_automatic_beat_is_distinguishable_from_a_session_s_own_entry() {
        let at = Timestamp::from_second(1_780_000_000).expect("a fixed instant");
        let manual = NewEntry::manual("read the task", at, None);
        let auto = NewEntry::beat("capture", "captured facts: person:milhouse", at, None);
        assert_eq!(manual.beat, None);
        assert_eq!(auto.beat.as_deref(), Some("capture"));

        let entry = |new: NewEntry| JournalEntry {
            id: EntryId("e1".into()),
            at: new.at,
            on: None,
            text: new.text,
            touched: None,
            beat: new.beat,
            closing_focus: new.closing_focus,
            closing: new.closing,
        };
        assert!(!entry(manual).is_auto());
        assert!(entry(auto).is_auto());
    }

    /// Normalization matches the mailbox body's, to a fixpoint — a store that
    /// rebuilds text line by line and one that keeps bytes must agree.
    #[test]
    fn an_entry_normalizes_its_line_endings_to_a_fixpoint() {
        assert_eq!(
            normalize_entry("  line one\r\nline two  "),
            "line one\nline two"
        );
        assert_eq!(
            normalize_entry("line one\r\r\nline two"),
            "line one\nline two"
        );
    }

    fn fields_of(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// **A role with no object, or an object with no moment, says nothing about
    /// the lease.** The keys a bot once held for the role are nobody's answer.
    #[test]
    fn a_role_with_no_claim_moment_is_held_by_nobody() {
        let momentless = fields_of(&[("holder", "gamma"), ("agent", "an-agent-id")]);
        for child in [None, Some(&momentless), Some(&fields_of(&[]))] {
            assert_eq!(role_state(child), RoleState::default(), "{child:?}");
        }
    }
}
