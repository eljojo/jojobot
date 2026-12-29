//! **The keys that a rule asks the writer of, and the labels of a claim, one row each**: how a key
//! is stored, who writes it, and what its value names (rules 381 and 710). The row makes the
//! constant, so no row's key has a name in the code before somebody says who writes it. A spelling is
//! stored in a fields bag and nothing outside this process declares it, so a case pins each one.

use super::EntityKind;
use Over::*;
use Writer::*;

/// **Who writes a key.** Who that is on one thing now is an arm of `Asked::may` in
/// `log/claims/who.rs`, and nothing a caller can reach (rule 360).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writer {
    /// A bot that the ceiling does not bind: a ceiling that its holder can move is no ceiling. The
    /// key is an ordinary field, folded like any other.
    Ceiling(Over),
    /// A bot above this one in the chart.
    Chart,
    /// On the instance's record the head of the chart, and any bot while the key holds nothing.
    Operator,
    /// On the instance's record the head of the chart.
    Head,
    /// The app a bot request is bound to.
    BoundApp,
    /// jojobot, on a bot request, from each write of the spec.
    Generation,
    /// A bot above the target of a bot request.
    Spec,
    /// jojobot alone, never a caller. A public write drops a copied value.
    Jojobot,
    /// jojobot, from a check-in. A write of one by a caller lands.
    CheckIn,
    /// jojobot, from the dates a thing holds.
    Due,
    /// Whoever writes the claim: the key describes the claim and never reaches the thing.
    Label,
}

impl Writer {
    /// Why no app may hold a grant for a key of this sort, or none when one may.
    pub fn never_granted(self) -> Option<&'static str> {
        Some(match self {
            Ceiling(_) | Chart | Operator | Head => "a guarded key",
            Jojobot => "a key that only jojobot writes",
            CheckIn | Due => "a key that makes a thing fall due",
            Label => "a key that labels a record",
            // Each call is judged by whom the request binds.
            BoundApp | Generation | Spec => return None,
        })
    }
}

/// What a ceiling binds: the thing it stands on, the bots with thoughts in a thread, or the bots
/// with claims in a thing of any kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Itself,
    Thoughts,
    Claims,
}

/// One key.
#[derive(Debug)]
pub struct Row {
    pub key: &'static str,
    pub writer: Writer,
    /// The kind of the one thing the value names, if it names one.
    pub names: Option<EntityKind>,
}

/// The row of `key`, if the build knows it.
pub fn row(key: &str) -> Option<&'static Row> {
    KEYS.iter().find(|row| row.key == key)
}

pub fn writer_of(key: &str) -> Option<Writer> {
    row(key).map(|row| row.writer)
}

/// The keys `writer` writes, in the order of the rows.
pub fn written_by(writer: Writer) -> impl Iterator<Item = &'static str> + Clone {
    let rows = KEYS.iter().filter(move |row| row.writer == writer);
    rows.map(|row| row.key)
}

/// **Whether a key binds a ceiling or the chart on every kind.** The keys of a bot request mean
/// something on a request alone, so a record that sets one is no setting of a ceiling.
pub fn binds(key: &str) -> bool {
    writer_of(key).is_some_and(|writer| match writer {
        Ceiling(_) | Chart | Operator | Head => true,
        BoundApp | Generation | Spec | Jojobot | CheckIn | Due | Label => false,
    })
}

macro_rules! keys {
    (@kind) => { None };
    (@kind $kind:ident) => { Some(EntityKind::$kind) };
    ($($(#[$doc:meta])* $name:ident = $key:literal, $writer:expr $(, names $kind:ident)?;)*) => {
        $($(#[$doc])* pub const $name: &str = $key;)*
        /// Every row. **The order is the order a refusal names the keys in**: of a request, the
        /// ones that no bot writes come first, because one of them bars whoever may write the rest.
        pub static KEYS: &[Row] = &[$(Row {
            key: $name,
            writer: $writer,
            names: keys!(@kind $($kind)?),
        }),*];
    };
}

keys! {
    /// **The key a bot's own capacity is read from.** A bot with none is uncapped: the same
    /// "nothing computes without the key" rule every other carrier in this store follows.
    THOUGHT_CAPACITY = "thought_capacity", Ceiling(Thoughts);
    /// **The key a thing's own record ceiling is read from.**
    RECORD_CAPACITY = "record_capacity", Ceiling(Claims);
    /// **The key a thought's own body cap is read from**, on the container that holds the room
    /// rather than on the thought itself. A container that writes it is bound by it wherever it is
    /// set. A container that never wrote it is bound by
    /// [`DEFAULT_THOUGHT_BODY_CAP`](super::DEFAULT_THOUGHT_BODY_CAP) only if it carries a
    /// [`THOUGHT_CAPACITY`]: the default is part of what a capacity means, never a rule on a thing
    /// that has no room.
    THOUGHT_BODY_CAP = "thought_body_cap", Ceiling(Itself);
    /// **The key a bot's own ageing threshold is read from**, on the thing that holds the room. It
    /// is how many runs a thought may go untouched before it ages out of the count. A bot with none
    /// ages on [`AGES_AFTER_RUNS`](super::AGES_AFTER_RUNS).
    THOUGHT_AGES_AFTER_RUNS = "thought_ages_after_runs", Ceiling(Thoughts);
    /// **The key a bot's own boot seats are read from**: how many of the bot's marked rules one
    /// boot carries. A bot with none carries [`crate::text::CARRIED_RULES`].
    RULE_SEATS = "rule_seats", Ceiling(Itself);
    /// **The key naming the role a bot claims at every boot.** A boot that names no `claim` claims
    /// this role as if it had; a bot with none boots as it always did.
    CLAIMS_ROLE = "claims_role", Ceiling(Itself);
    /// **The key a bot holds to say its role claims name a runtime agent.** The
    /// value `true` sets it.
    REQUIRES_AGENT = "requires_agent", Ceiling(Itself);
    /// **The key a bot's manager is written under.** The chart is a chain of these.
    REPORTS_TO = "reports_to", Chart, names BOT;
    /// The instance list of bots permitted to post to its operator.
    OPERATOR_POSTERS = "operator_posters", Head;
    /// **The key that names the operator**, on the instance's own record. It decides
    /// whose box operator mail lands in.
    OPERATOR = "operator", Operator, names PERSON;
    /// What the bound app saw running.
    OBSERVED_STATE = "observed_state", BoundApp;
    /// The generation the bound app last acted on.
    OBSERVED_GENERATION = "observed_generation", BoundApp;
    /// The app's own reference to what it started.
    RUNTIME_REF = "runtime_ref", BoundApp;
    /// How the app's last attempt ended.
    LAST_RESULT = "last_result", BoundApp;
    /// **The generation of the spec**, worked out by jojobot and never sent. A write
    /// of any spec key raises it.
    GENERATION = "generation", Generation;
    /// The bot the request is for. Fixed once the request exists.
    TARGET_BOT = "target_bot", Spec, names BOT;
    /// Whether the bot should run: `running` or `stopped`.
    DESIRED = "desired", Spec;
    /// The machine the bot should run on.
    MACHINE = "machine", Spec;
    /// The model the bot should run with.
    MODEL = "model", Spec;
    /// The name of the one app that reports on the request.
    BOUND_APP = "bound_app", Spec;
    /// **The key the stamp is stored under**, a moment on the thing, when defrag writes.
    DEFRAGGED_AT = "defragged_at", Jojobot;
    /// **The label on the one record that marks a thing reviewed**, a field of that
    /// record and never of the thing. Written when defrag marks a thing.
    REVIEW_MARK = "review_mark", Jojobot;
    /// A record generated to carry settings, never a caller's authored claim.
    /// Kept on the record alone, so the label never becomes one of the settings.
    SETTINGS_RECORD = "settings_record", Jojobot;
    /// **The label on a record jojobot writes about an act of its own**, a field of
    /// that record and never of the thing: the history of a restore, the reason a
    /// rename was let through. The act asked for no record, so the record forces no
    /// decision about what to keep and takes no slot (see
    /// [`takes_no_slot`](super::capacity::takes_no_slot)). The value names the act.
    ENGINE_RECORD = "engine_record", Jojobot;
    /// **The release notes a bot has been told**, by id, a comma list on the bot. Only
    /// jojobot writes it: the start pass after a note reaches the bot's box, and the
    /// creation of a bot, which is told every note its build ships (rule 493). It lives
    /// on the bot rather than in the box, so a quarantine or a box repair cannot undo
    /// it.
    RELEASE_NOTES_TOLD = "release_notes_told", Jojobot;
    /// **Why a claim was archived**, when the archive said. It rides on the archived
    /// record's own fields and never reaches the thing, and it leaves the claim's
    /// details as they were.
    ARCHIVE_REASON = "archive_reason", Jojobot;
    /// **What the last check-in found** — one of [`Outcome`](crate::attention::Outcome)'s three
    /// tokens. Its history is the record the operator asked for: a skipped cycle and a completed
    /// one advance the schedule identically, and this is what tells them apart afterwards.
    OUTCOME = "outcome", CheckIn;
    /// **The day of the last check-in** — what *when did I last do this* reads,
    /// and it is a different question from [`COUNTS_FROM`]. Every check-in writes
    /// it, a snooze included: a snooze is a check-in that recorded a decision, and
    /// a rhythm whose last contact was a snooze has not gone unattended.
    LAST_CHECK_IN = "last_check_in", CheckIn;
    /// **The date this cycle counts from.** The rhythm is next due
    /// [`CADENCE_DAYS`](crate::attention::CADENCE_DAYS) after it, which is the whole of the overdue
    /// arithmetic.
    ///
    /// It is a STORED date rather than one recomputed on every read, because recomputing it means
    /// reading every check-in ever recorded and folding them in order — the scan the projection
    /// exists to replace. A consuming check-in moves it; a snooze leaves it exactly where it was,
    /// which is how a snoozed rhythm returns at its own date instead of at a later one.
    ///
    /// **The check-in that opens a loop supplies it**, from that check-in's own date — see
    /// [`check_in`](crate::attention::check_in). So no caller ever has to type it, which is what
    /// makes *do not send this key* a rule a caller can actually keep.
    COUNTS_FROM = "counts_from", CheckIn;
    /// **The day a thing is next due, computed once and stored** —
    /// never read arithmetic-first. A read trusts this key exactly as it trusts
    /// any other; the arithmetic that keeps it current runs at write time, on
    /// whichever write touched one of the [`read_keys`](crate::attention::read_keys).
    /// See [`day_held_after`](crate::attention::day_held_after).
    ///
    /// **Holds a date while [`owed`](crate::attention::owed) answers `Due::On`, and the day of
    /// the write that left it unreadable while the answer is `Due::Unreadable`.**
    /// A thing that is owed and cannot say when is late from the day it became so,
    /// and the owed read selects on this key alone, so a thing without it would never
    /// reach the part of the read that sorts the unreadable first. Becoming readable
    /// overwrites the day with the real one, and finishing the thing removes it.
    /// A thing whose answer is `Never` or `NotYetOpened` is not represented by a
    /// value here: the write that leaves it so removes the stale one.
    DUE_ON = "due_on", Due;
    /// **Where a machine-read claim was read**, and it is required on one.
    ///
    /// The system that was read — an app, a service, a statement. It is a field on
    /// the claim rather than an edge because a claim carries ONE edge, and spending
    /// it here would forbid the claim from also saying where it happened or who it
    /// is about.
    READ_FROM = "read_from", Label;
    /// **What was read there**, when the reader has a handle for it: a reference,
    /// an id, a line. Optional — the system is what a later reader needs to go
    /// back to, and refusing a claim for want of an identifier would push an agent
    /// to file it as a guess, which is the answer this provenance exists to stop.
    READ_REF = "read_ref", Label;
    /// Whether the rule takes one of the seats of its bot: `true`.
    STARRED = "starred", Label;
    /// What a rule is about.
    SUBJECT = "subject", Label;
    /// What a rule is for.
    PURPOSE = "purpose", Label;
    /// Who wrote the claim down.
    RECORDED_BY = "recorded_by", Label;
}
