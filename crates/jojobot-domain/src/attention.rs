//! Attention — what deserves the user's eyes: watches, decay items, rhythms,
//! quiet plants, the focus surface. Consumes the graph; decides what surfaces
//! at boot and in shapes.
//!
//! # A late check-in advances from a default, and a caller may name another
//!
//! When a check-in is recorded after the moment it was due, the rhythm advances
//! from one of two dates: the date it was due, or the date the check-in
//! happened. A rhythm that names neither takes the default for its cadence: a
//! calendar rule counts from the due day, a number of days from the check-in
//! day. A capture that sends a cadence says which default it applied.
//!
//! Why the choice matters: the two dates put the next due day in different
//! places, and nothing clamps either. Counting from the due date keeps a loop on
//! its grid whatever day the check-in happens on, and when a check-in is a
//! cycle or more late it can leave the next due day already past. Counting from
//! the check-in date moves every later due day with the check-in: a late one
//! pushes them later and an early one pulls them earlier. A calendar rule's next
//! due day is the first day the rule occurs after the date counted from, so on a
//! late check-in the two part company only when at least one whole occurrence
//! falls between the due day and the check-in day; on an early check-in the
//! check-in date leaves the next due day on the day it was already due. The
//! reducer and the procedure text take the answer from one place, or they
//! disagree about which date a rhythm counts from.
//!
//! # What this module is, and what it is not
//!
//! **Arithmetic on a declared cadence and a recorded date, and no judgement.**
//! It says what is owed as of a date somebody names; it never
//! decides that one should run, never runs one, and never reads a clock. The
//! date is an argument, so *what is overdue as of next Friday* is a question
//! that can be asked, and every answer here is a function of what it was
//! handed.

use std::collections::BTreeMap;

use jiff::civil::Date;

use crate::memory::completion::{self, Completion, completion_with};
use crate::memory::types;

/// **The cadence, in days.** A cadence is always TIME: the time prompts the
/// check, and what the check measures — a distance, a reading, a count — is a
/// field on the check-in rather than a unit of the schedule.
pub const CADENCE_DAYS: &str = "cadence_days";

/// **A calendar rule instead of a number of days**: an RFC 5545 `RRULE` value
/// such as `FREQ=MONTHLY;BYMONTHDAY=1`. A rhythm holds this or
/// [`CADENCE_DAYS`], never both. Dates only: see [`crate::recurrence`].
pub const RRULE: &str = "rrule";

/// **The day an `rrule` was first counted from**, written once by the check-in
/// that opens the loop. The rule is expanded from this day for the life of the
/// loop, which is what keeps an `INTERVAL` on the same weeks however late a
/// check-in is. A loop that holds none is anchored at its basis.
pub const ANCHORED_ON: &str = "anchored_on";

/// **Which date the next cycle counts from**, as a policy: one of
/// [`AdvancesFrom`]'s two tokens. Paired with [`COUNTS_FROM`], which holds the
/// date that policy chose.
pub const ADVANCES_FROM: &str = "advances_from";

/// **The date this cycle counts from.** The rhythm is next due
/// [`CADENCE_DAYS`] after it, which is the whole of the overdue arithmetic.
///
/// It is a STORED date rather than one recomputed on every read, because
/// recomputing it means reading every check-in ever recorded and folding them
/// in order — the scan the projection exists to replace. A consuming check-in
/// moves it; a snooze leaves it exactly where it was, which is how a snoozed
/// rhythm returns at its own date instead of at a later one.
///
/// **The check-in that opens a loop supplies it**, from that check-in's own
/// date — see [`check_in`]. So no caller ever has to type it, which is what
/// makes *do not send this key* a rule a caller can actually keep.
pub const COUNTS_FROM: &str = "counts_from";

/// **The day a snooze lasts until.** A snoozed loop is not owed again before
/// this day, and on it the loop comes back and is acted on again. The loop
/// falls due on the later of this day and its own due day, so a snooze never
/// brings a loop forward.
///
/// It is written by a snooze check-in, and **it counts only while the loop's
/// last check-in was a snooze** ([`OUTCOME`] is `snoozed`): the next `ran` or
/// `skipped` check-in changes the outcome, which ends the snooze with no write.
/// The old day stays in the record as history. A capture cannot take a key off
/// a loop, and a kind's date key refuses a blank value, so no write could
/// clear it. It does not move [`COUNTS_FROM`]: the cycle is still not consumed,
/// so a run after the snooze counts from where the loop was.
pub const SNOOZED_UNTIL: &str = "snoozed_until";

/// **The day of the last check-in** — what *when did I last do this* reads,
/// and it is a different question from [`COUNTS_FROM`]. Every check-in writes
/// it, a snooze included: a snooze is a check-in that recorded a decision, and
/// a rhythm whose last contact was a snooze has not gone unattended.
pub const LAST_CHECK_IN: &str = "last_check_in";

/// **What the last check-in found** — one of [`Outcome`]'s three tokens. Its
/// history is the record the operator asked for: a skipped cycle and a
/// completed one advance the schedule identically, and this is what tells them
/// apart afterwards.
pub const OUTCOME: &str = "outcome";

/// **The day this carrier's thing is next due, computed once and stored** —
/// never read arithmetic-first. A read trusts this key exactly as it trusts
/// any other; the arithmetic that keeps it current runs at write time, on
/// whichever write touched a key a carrier's [`Carrier::interface`] names.
/// See [`moved_due_moment`].
///
/// **Holds a date while the carrier's own answer is [`Due::On`], and the day of
/// the write that left it unreadable while the answer is [`Due::Unreadable`].**
/// A thing that is owed and cannot say when is late from the day it became so,
/// and the owed read selects on this key alone, so a thing without it would never
/// reach the part of the read that sorts the unreadable first. Becoming readable
/// overwrites the day with the real one, and finishing the thing removes it.
/// A thing whose answer is `Never` or `NotYetOpened` is not represented by a
/// value here. [`moved_due_moment`] says so via [`DueMove::Cleared`] — a write
/// that clears a key the schedule reads from acts on it and removes the stale
/// value; a write that only adds or changes field values has nothing in its
/// own shape to act on it with, since it has no way to take a key off a record.
pub const DUE_ON: &str = "due_on";

/// **The keys jojobot writes on a thing by its own arithmetic**: what a
/// check-in records and the stored due moment. They are the thing's state, so a
/// caller's later edit of one on the record that holds it goes on reaching the
/// thing and is never refused as a key in the other bag
/// ([`crate::memory::classes_for_write`]).
pub const COMPUTED_KEYS: [&str; 4] = [OUTCOME, LAST_CHECK_IN, COUNTS_FROM, DUE_ON];

/// **What a check-in found, and whether the cycle is consumed.**
///
/// Three rather than two, because *it happened* and *it did not happen and the
/// cycle moves on anyway* are different facts about the same schedule, and the
/// difference is only readable later if it was recorded at the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It happened. The cycle advances.
    Ran,
    /// It did not happen, and the cycle advances as if it had. The record says
    /// plainly that it did not, which is what makes a skipped cycle
    /// distinguishable from a completed one in the history.
    Skipped,
    /// **The cycle is not consumed.** The rhythm comes back at its own date and
    /// is acted on again, so nothing about the schedule moves.
    Snoozed,
}

impl Outcome {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            Outcome::Ran => "ran",
            Outcome::Skipped => "skipped",
            Outcome::Snoozed => "snoozed",
        }
    }

    /// The outcome a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<Outcome> {
        match token.trim() {
            "ran" => Some(Outcome::Ran),
            "skipped" => Some(Outcome::Skipped),
            "snoozed" => Some(Outcome::Snoozed),
            _ => None,
        }
    }

    /// **Does this outcome consume the cycle** — the one property that
    /// separates the three.
    pub fn consumes_the_cycle(self) -> bool {
        match self {
            Outcome::Ran | Outcome::Skipped => true,
            Outcome::Snoozed => false,
        }
    }

    /// Every outcome there is, for a refusal that has to offer them.
    pub const ALL: [Outcome; 3] = [Outcome::Ran, Outcome::Skipped, Outcome::Snoozed];
}

/// **Which date the next cycle counts from**, when a check-in lands after the
/// day it was due.
///
/// A rhythm that names none takes the default for its cadence
/// ([`Cadence::default_advances_from`]), as this module's header describes.
/// The two answers diverge whenever the check-in is not on the due day: a late
/// check-in puts the next due day later under `CheckInDate` than under
/// `DueDate`, and an early one puts it earlier, with no clamp on either. For a
/// calendar rule a late check-in diverges only when at least one whole
/// occurrence of the rule falls between the due day and the check-in day. A
/// caller who needs the other answer may name one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvancesFrom {
    /// From the date it fell due. A check-in a week late still puts the next
    /// one a cadence after the ORIGINAL date — which keeps a weekly loop on
    /// its day of the week, and which can leave the next one already in the
    /// past.
    DueDate,
    /// From the date the check-in happened. The schedule drifts with the
    /// doing, and the next one is always a whole cadence away.
    CheckInDate,
}

impl AdvancesFrom {
    /// The token this reads and writes as.
    pub fn as_token(self) -> &'static str {
        match self {
            AdvancesFrom::DueDate => "due_date",
            AdvancesFrom::CheckInDate => "check_in_date",
        }
    }

    /// The choice a token names, or nothing when it names none.
    pub fn of_token(token: &str) -> Option<AdvancesFrom> {
        match token.trim() {
            "due_date" => Some(AdvancesFrom::DueDate),
            "check_in_date" => Some(AdvancesFrom::CheckInDate),
            _ => None,
        }
    }

    /// Both choices, for a refusal that has to offer them.
    pub const ALL: [AdvancesFrom; 2] = [AdvancesFrom::DueDate, AdvancesFrom::CheckInDate];

    /// **The one place the default is written**: a calendar rule counts from the
    /// day it fell due, which keeps "the 1st of every month" on the 1st, and a
    /// number of days counts from the day it was done.
    pub fn default_for(is_calendar_rule: bool) -> AdvancesFrom {
        if is_calendar_rule {
            AdvancesFrom::DueDate
        } else {
            AdvancesFrom::CheckInDate
        }
    }
}

/// **Why a rhythm cannot take a check-in.** Each one is a key the rhythm does
/// not hold, or holds as something this vocabulary does not contain — never a
/// failure and never a guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSchedulable {
    /// The key at fault.
    pub(crate) key: &'static str,
    /// What the rhythm holds under it, when it holds anything. `None` is the
    /// key nobody wrote, and the two need different repairs: one is a value to
    /// correct, the other is a value to add.
    pub(crate) held: Option<String>,
    /// The values this key accepts, when it is a vocabulary. Empty for a key
    /// whose value is a number or a date.
    pub(crate) accepts: Vec<&'static str>,
    /// **Set when the loop has no basis and a consuming outcome would have
    /// supplied it.** The repair is a different outcome rather than a key to
    /// capture, so the sentence and the way through are both different — and
    /// telling this caller to capture the missing key would send them to type
    /// the one value a check-in exists to derive.
    pub(crate) a_consuming_outcome_would_open_it: bool,
    /// **Set when the rhythm holds two cadences**: the other key it holds
    /// beside `key`. A rhythm repeats one way.
    pub(crate) also_holds: Option<&'static str>,
}

impl NotSchedulable {
    /// **Whether this refusal already carries its own way through.**
    ///
    /// A caller composing advice around it needs to know: every other refusal
    /// here names a key to capture, and this one names an outcome to send
    /// instead. Appending the usual advice to it would contradict it.
    pub fn names_its_own_way_through(&self) -> bool {
        self.a_consuming_outcome_would_open_it
    }
}

impl std::fmt::Display for NotSchedulable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let accepts = if self.accepts.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.accepts.join(" or "))
        };
        if self.a_consuming_outcome_would_open_it {
            let opens = Outcome::ALL
                .iter()
                .filter(|outcome| outcome.consumes_the_cycle())
                .map(|outcome| format!("'{}'", outcome.as_token()))
                .collect::<Vec<_>>()
                .join(" or ");
            return write!(
                f,
                "this loop has no basis yet and a snooze does not open one, because a snooze is \
                 the outcome that leaves a schedule where it was and there is no schedule here to \
                 leave. Check in with {opens}, dated the day the loop last ran, and jojobot works \
                 the basis out from there"
            );
        }
        if let Some(other) = self.also_holds {
            return write!(
                f,
                "this rhythm holds both '{}' and '{other}', and a rhythm repeats one way. Keep \
                 one: '{CADENCE_DAYS}' for every N days, or '{RRULE}' for a calendar rule",
                self.key
            );
        }
        match &self.held {
            None if self.key == CADENCE_DAYS => write!(
                f,
                "this rhythm holds no cadence, so nothing here can say when the next cycle falls \
                 due. Send '{CADENCE_DAYS}' for every N days, or '{RRULE}' for a calendar rule \
                 such as FREQ=MONTHLY;BYMONTHDAY=1"
            ),
            None => write!(
                f,
                "this rhythm holds no '{}'{accepts}, so nothing here can say when the next cycle \
                 falls due",
                self.key
            ),
            Some(held) if self.key == RRULE => write!(
                f,
                "this rhythm's '{RRULE}' holds '{held}', which is not a recurrence rule it can \
                 use: send an RFC 5545 rule by date alone, such as FREQ=MONTHLY;BYMONTHDAY=1, \
                 with no COUNT, UNTIL or time of day"
            ),
            Some(held) => write!(
                f,
                "this rhythm's '{}' holds '{held}', which is not a value this reads{accepts}",
                self.key
            ),
        }
    }
}

/// **How a cycle is measured**: a number of days, or a calendar rule. One type
/// so every reader keeps calling [`Schedule`] and the arithmetic stays here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cadence {
    /// A fixed number of days.
    Days(i32),
    /// A calendar rule, anchored to the day the loop was opened.
    Rule(crate::recurrence::Recurrence),
}

impl Cadence {
    /// **The day the next cycle falls due, counting from `from`**: a number of
    /// days after it, or the first day the rule occurs on that is after it.
    fn due_after(&self, from: Date) -> Date {
        match self {
            // A cadence that runs off the end of the calendar is a value no
            // rhythm carries; the saturating answer keeps the read total, and
            // a date that cannot move further is one nothing is overdue by.
            Cadence::Days(days) => from
                .checked_add(jiff::Span::new().days(*days))
                .unwrap_or(Date::MAX),
            Cadence::Rule(rule) => rule.first_after(from).unwrap_or(Date::MAX),
        }
    }

    /// **The policy a rhythm gets when it names none**, as
    /// [`AdvancesFrom::default_for`] says.
    pub fn default_advances_from(&self) -> AdvancesFrom {
        AdvancesFrom::default_for(matches!(self, Cadence::Rule(_)))
    }
}

/// A rhythm's schedule, read off the fields it holds.
///
/// It is built from the FOLDED fields — every write on the thing, projected to
/// one value per key — because a rhythm is described a record at a time: the
/// record that set it up carries the cadence, and each check-in since carries
/// what it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    /// How a cycle is measured.
    pub(crate) cadence: Cadence,
    /// Which date the next cycle counts from, when a check-in is late.
    pub(crate) advances_from: AdvancesFrom,
    /// The date this cycle counts from.
    pub(crate) counts_from: Date,
    /// **The day a snooze lasts until**, when one is held. It never moves
    /// [`Schedule::counts_from`]; it only holds the loop back from falling due.
    pub(crate) snoozed_until: Option<Date>,
}

impl Schedule {
    /// **The date this rhythm is next due on its own**: a cadence after the
    /// date it counts from, whatever a snooze says. The next cycle counts from
    /// this and never from the snooze day, which is what keeps a snooze from
    /// moving the schedule.
    fn cycle_due_on(&self) -> Date {
        self.cadence.due_after(self.counts_from)
    }

    /// **The date this rhythm is next due**: the later of its own due day and
    /// the day a snooze lasts until. A snooze holds a loop back and never
    /// brings one forward.
    pub fn due_on(&self) -> Date {
        let own = self.cycle_due_on();
        self.snoozed_until.map_or(own, |until| own.max(until))
    }

    /// **Has this rhythm gone quiet as of `as_of`** — due on that day or
    /// before it. The day it falls due is a day it is due, not the day after.
    pub fn overdue_on(&self, as_of: Date) -> bool {
        self.due_on() <= as_of
    }

    /// **The schedule this rhythm has after a check-in on `on`.**
    ///
    /// A consuming outcome moves the date the cycle counts from and ends any
    /// snooze; a snooze returns the schedule unchanged, which is what makes
    /// the rhythm come back at its own date rather than a cadence later.
    pub fn after(&self, outcome: Outcome, on: Date) -> Schedule {
        if !outcome.consumes_the_cycle() {
            return self.clone();
        }
        let counts_from = match self.advances_from {
            AdvancesFrom::DueDate => self.cycle_due_on(),
            AdvancesFrom::CheckInDate => on,
        };
        Schedule {
            counts_from,
            snoozed_until: None,
            ..self.clone()
        }
    }
}

/// **A number of days a cycle lasts**: a whole number above zero.
fn days_of(held: &str) -> Option<i32> {
    held.parse::<i32>().ok().filter(|days| *days > 0)
}

/// **How a rhythm repeats, in words**: "every 7 days", or a calendar rule such as
/// "on day 1 of every month". Read the way [`schedule_of`] reads the cadence, so a
/// page and a due day cannot disagree about it, and without the basis, so a loop
/// not yet checked in still says how it repeats. `None` when it holds no cadence,
/// holds two, or holds one this cannot read.
pub fn cadence_in_words(fields: &BTreeMap<String, String>) -> Option<String> {
    let held = |key: &str| fields.get(key).map(|v| v.trim()).filter(|v| !v.is_empty());
    match (held(CADENCE_DAYS), held(RRULE)) {
        (Some(days), None) => days_of(days).map(|days| format!("every {days} days")),
        (None, Some(rule)) => crate::recurrence::Recurrence::describe(rule).ok(),
        _ => None,
    }
}

/// **Read a rhythm's schedule off what it holds**, or say which key stops it.
///
/// The cadence and the basis are never defaulted: a rhythm missing either is
/// one nothing can compute a due date for, and the answer names the key rather
/// than picking a value that would be wrong in a way nobody could see. **The
/// policy is the one default** ([`Cadence::default_advances_from`]), decided
/// here beside the cadence and nowhere else; a policy a rhythm names always
/// wins.
pub fn schedule_of(fields: &BTreeMap<String, String>) -> Result<Schedule, NotSchedulable> {
    let held = |key: &str| fields.get(key).map(|v| v.trim()).filter(|v| !v.is_empty());
    // The rule is checked for its shape first and anchored last, because its
    // anchor can be the basis, which is read after the policy.
    let rule = match (held(CADENCE_DAYS), held(RRULE)) {
        (Some(_), Some(rule)) => {
            return Err(NotSchedulable {
                key: RRULE,
                held: Some(rule.to_string()),
                accepts: Vec::new(),
                a_consuming_outcome_would_open_it: false,
                also_holds: Some(CADENCE_DAYS),
            });
        }
        (None, Some(rule)) => {
            crate::recurrence::Recurrence::check(rule).map_err(|_| NotSchedulable {
                key: RRULE,
                held: Some(rule.to_string()),
                accepts: Vec::new(),
                a_consuming_outcome_would_open_it: false,
                also_holds: None,
            })?;
            Some(rule)
        }
        _ => None,
    };
    let days = if rule.is_none() {
        Some(read(fields, CADENCE_DAYS, &[], days_of)?)
    } else {
        None
    };
    let named_policy = match held(ADVANCES_FROM) {
        None => None,
        Some(_) => Some(read(
            fields,
            ADVANCES_FROM,
            &AdvancesFrom::ALL.map(AdvancesFrom::as_token),
            AdvancesFrom::of_token,
        )?),
    };
    let counts_from = read(fields, COUNTS_FROM, &[], |held| held.parse::<Date>().ok())?;
    let cadence = match (days, rule) {
        (Some(days), _) => Cadence::Days(days),
        (None, Some(rule)) => {
            let anchor = read(fields, rule_anchor_key(fields), &[], |held| {
                held.parse::<Date>().ok()
            })?;
            Cadence::Rule(
                crate::recurrence::Recurrence::new(rule, anchor).map_err(|_| NotSchedulable {
                    key: RRULE,
                    held: Some(rule.to_string()),
                    accepts: Vec::new(),
                    a_consuming_outcome_would_open_it: false,
                    also_holds: None,
                })?,
            )
        }
        (None, None) => unreachable!("a rhythm with neither shape returned above"),
    };
    let advances_from = named_policy.unwrap_or_else(|| cadence.default_advances_from());
    // **Optional, unlike the cadence and the basis**: most loops are not snoozed. The day
    // counts only while the last check-in was the snooze that named it, so a
    // day left from an earlier snooze is not read at all, and one that is not
    // a date is loud only while it would hold the loop back.
    let snoozed = fields
        .get(OUTCOME)
        .is_some_and(|held| Outcome::of_token(held) == Some(Outcome::Snoozed));
    let snoozed_until = match read(fields, SNOOZED_UNTIL, &[], |held| held.parse::<Date>().ok()) {
        Ok(day) if snoozed => Some(day),
        Ok(_) => None,
        Err(why) if why.held.is_none() || !snoozed => None,
        Err(why) => return Err(why),
    };
    Ok(Schedule {
        cadence,
        advances_from,
        counts_from,
        snoozed_until,
    })
}

/// **The key a calendar rule runs from on this loop**: the day it was anchored
/// on once a check-in has anchored it, else the basis the loop counts from. The
/// one place that says so, for the schedule a loop reads and for the check a
/// write makes of a rule.
pub fn rule_anchor_key(fields: &BTreeMap<String, String>) -> &'static str {
    if fields
        .get(ANCHORED_ON)
        .is_some_and(|held| !held.trim().is_empty())
    {
        ANCHORED_ON
    } else {
        COUNTS_FROM
    }
}

/// **The policy a rhythm gets because it names none**, when it holds a cadence
/// and no `advances_from` — for a receipt that says which default it applied.
/// `None` when it names one, or holds no cadence to default from.
pub fn defaulted_advances_from(fields: &BTreeMap<String, String>) -> Option<AdvancesFrom> {
    let held = |key: &str| fields.get(key).is_some_and(|v| !v.trim().is_empty());
    if held(ADVANCES_FROM) {
        return None;
    }
    match (held(CADENCE_DAYS), held(RRULE)) {
        (true, false) => Some(AdvancesFrom::default_for(false)),
        (false, true) => Some(AdvancesFrom::default_for(true)),
        _ => None,
    }
}

/// One key of a schedule, read through its own parser — so a key nobody wrote
/// and a key holding something unreadable come back as the two different
/// answers they are.
fn read<T>(
    fields: &BTreeMap<String, String>,
    key: &'static str,
    accepts: &[&'static str],
    parse: impl Fn(&str) -> Option<T>,
) -> Result<T, NotSchedulable> {
    let held = fields.get(key).map(|v| v.trim()).filter(|v| !v.is_empty());
    let refuse = |held: Option<&str>| NotSchedulable {
        key,
        held: held.map(str::to_string),
        accepts: accepts.to_vec(),
        // Set by `check_in`, which is the only place that knows the outcome.
        a_consuming_outcome_would_open_it: false,
        also_holds: None,
    };
    let held = held.ok_or_else(|| refuse(None))?;
    parse(held).ok_or_else(|| refuse(Some(held)))
}

/// **When one of these falls due, as this carrier computes it.**
///
/// Three answers rather than two, and the third is the whole reason this is not
/// a boolean. A thing that carries no due moment at all is not late — it is
/// simply not that sort of thing, or not yet. A thing whose carrier says it
/// SHOULD have one and cannot compute it is late and loud, because the
/// alternative is a half-built loop that surfaces at no read ever and is never
/// heard from again.
///
/// **A boolean collapses the first two into one answer**, which is the defect
/// this shape exists to avoid: an overdue check that returns true whenever it
/// cannot read a schedule marks every person, place and project overdue, since
/// none of them has a schedule to read.
///
/// **A fourth answer draws the same line one level in.** A thing that
/// SHOULD have a schedule and genuinely cannot say what it is (a key missing
/// or a value that will not parse) is [`Due::Unreadable`] — but a cadence and
/// a policy with no basis yet is not that: it is what declaring the loop
/// leaves behind before its first check-in, and [`Due::Unreadable`] would
/// report it late on the day it was created. Collapsing the two the way
/// `Never`/`Unreadable` used to be collapsed marks every fresh loop overdue
/// before a cycle could possibly have elapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// **Nothing here falls due.** The thing carries none of what this carrier
    /// computes a due moment from, so there is nothing to be late about.
    Never,
    /// The day it fell or falls due.
    On(Date),
    /// **A cadence and a policy are declared, and the loop has never been
    /// checked in.** Not a defect: it is the shape `add_entity` plus nothing
    /// else leaves behind, and it stays this way, unowed, until the first
    /// check-in opens it.
    NotYetOpened,
    /// **It should have a due moment and cannot say what it is.** Late, loudly,
    /// and it comes back carrying its fields so a reader can see which key it
    /// is short of.
    Unreadable,
}

impl Due {
    /// **Has this moment passed, as of the day the read was asked about.**
    pub fn owed_on(self, as_of: Date) -> bool {
        match self {
            Due::Never => false,
            Due::On(day) => day <= as_of,
            Due::NotYetOpened => false,
            Due::Unreadable => true,
        }
    }

    /// **A sort key for how overdue this is, oldest due first** — "which has
    /// gone quiet longest" answered by the order a caller sorts an
    /// already-[`owed_on`]-filtered set by, rather than a date nobody was
    /// handed.
    ///
    /// [`Due::Unreadable`] sorts before every dated one: it is late, loudly,
    /// and nothing here can say exactly how late, so it does not hide behind
    /// something that can be measured. [`Due::Never`] and
    /// [`Due::NotYetOpened`] sort last — `owed_on` never lets either through,
    /// so this only matters to a caller that sorts without filtering first.
    pub fn staleness(self) -> (u8, Date) {
        match self {
            Due::Unreadable => (0, Date::MIN),
            Due::On(day) => (1, day),
            Due::Never | Due::NotYetOpened => (2, Date::MAX),
        }
    }

    /// **How many days past `as_of` this fell due — the number `staleness`
    /// orders by, stated rather than left for a caller to re-derive from a
    /// date it was never given.**
    ///
    /// `None` on [`Due::Unreadable`]: nothing here can say exactly how late
    /// it is, so this states no number rather than guessing one — the same
    /// reason `staleness` sorts it first instead of behind a measured date.
    /// `None` too on [`Due::Never`] and [`Due::NotYetOpened`], which
    /// `owed_on` never lets a caller reach in the first place.
    pub fn days_overdue(self, as_of: Date) -> Option<i64> {
        match self {
            Due::On(day) => as_of.since(day).ok().map(|span| span.get_days().into()),
            Due::Unreadable | Due::Never | Due::NotYetOpened => None,
        }
    }
}

/// **How a SORT of thing says when one of its things falls due.**
///
/// The read asks what is owed and compares a moment to a day; it never knows
/// how any particular sort of thing computes that moment. A loop's is its
/// schedule; the next carrier's will be something else, and it lands by
/// answering here rather than by the read growing a branch.
///
/// **Found by what a thing carries, never by its kind.** A carrier names a
/// structural interface — the same [`types::DeclaredType`] shape
/// `answers_type` already matches things against — rather than a kind token,
/// so a thing of a kind this file has never heard of is still this carrier's
/// business the moment its fields answer the interface. One matcher serves
/// both questions (rule 51); a kind is what a write is refused for holding
/// too little of, and a carrier's interface refuses nothing.
pub trait Carrier: Send + Sync {
    /// **The keys that make a thing this carrier's business.** Structural:
    /// nothing here is asked what kind produced the fields, only what they
    /// hold. See [`types::DeclaredType::matched_by`].
    fn interface(&self) -> types::DeclaredType;
    /// **Keys this carrier's answer reads that do not make a thing its
    /// business.** A write naming one of them can move the due moment, so the
    /// mover watches them beside the interface's own keys. They stay out of the
    /// interface because that is what a thing is FOUND by: a key as common as
    /// `outcome` there would make any thing carrying it a loop, and loudly
    /// late. None by default.
    fn also_reads(&self) -> &'static [&'static str] {
        &[]
    }
    /// When this thing falls due, read off what it holds.
    fn due(&self, fields: &BTreeMap<String, String>) -> Due;
    /// **Whether the day [`Carrier::due`] answers is jojobot's own arithmetic.**
    /// A carrier that copies a date the caller wrote answers `false`, so a
    /// record carrying that date stays the caller's word. One that works the
    /// day out from other keys answers `true`, and the record carrying it is a
    /// derivation. `false` by default.
    fn derives_due(&self) -> bool {
        false
    }
    /// **The key that stops a thing falling due while it keeps its day**, and
    /// the words it holds. A carrier whose day is required by its kind cannot
    /// be told to forget it, so ending is the way out. None by default.
    fn ending(&self) -> Option<Ending> {
        None
    }
    /// **Why [`Carrier::due`] answers [`Due::Unreadable`]** for these fields,
    /// when the carrier can say. None by default, and None for a thing it can
    /// read.
    fn unreadable_because(&self, _fields: &BTreeMap<String, String>) -> Option<Unreadable> {
        None
    }
}

/// **Why a carrier cannot say when a thing falls due**: the keys of its schedule
/// the thing does not hold, and the keys it holds that will not parse.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Unreadable {
    /// Keys the schedule needs and the thing does not hold.
    pub lacks: Vec<&'static str>,
    /// Keys the thing holds that the schedule cannot read.
    pub will_not_parse: Vec<&'static str>,
}

/// **How a thing stops falling due without losing its day.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ending {
    /// The key to write.
    pub key: &'static str,
    /// The words it holds.
    pub words: Vec<&'static str>,
    /// **Whether any word ends it.** `false` for a carrier whose key holds one of
    /// `words` and whose day its kind requires, so ending is the only way out.
    /// `true` for a carrier whose day is optional: `words` are then examples, and
    /// clearing the source of the day is a second way out that erases the date.
    pub any_word: bool,
}

/// **The loop carrier**: a rhythm falls due a cadence after the date its cycle
/// counts from.
pub struct Rhythms;

impl Carrier for Rhythms {
    /// **A loop's due day is a cadence after a basis**, worked out by jojobot
    /// from keys that are not themselves a day anyone said.
    fn derives_due(&self) -> bool {
        true
    }

    /// **A cadence, a policy and a basis — none of them required here.** A
    /// thing holding any one of the three is this carrier's business; which
    /// of them it is missing, and whether that is a defect or simply not yet
    /// opened, is [`Rhythms::due`]'s question, not this interface's.
    fn interface(&self) -> types::DeclaredType {
        types::DeclaredType::new(
            "is-due",
            vec![
                types::Field::new(CADENCE_DAYS, types::ValueType::Number),
                types::Field::new(RRULE, types::ValueType::Text),
                types::Field::one_of(ADVANCES_FROM, AdvancesFrom::ALL.map(AdvancesFrom::as_token)),
                types::Field::new(COUNTS_FROM, types::ValueType::Date),
                types::Field::new(ANCHORED_ON, types::ValueType::Date),
                types::Field::new(SNOOZED_UNTIL, types::ValueType::Date),
            ],
        )
    }

    /// **The outcome decides whether a held snooze day counts**, so a write
    /// that changes only the outcome can move the due moment.
    fn also_reads(&self) -> &'static [&'static str] {
        &[OUTCOME]
    }

    /// **A loop carrying none of the schedule is not late.** It is a loop
    /// somebody wrote down and has not put a schedule on — the fern, watered
    /// when it looks dry — and nagging it would be inventing a promise nobody
    /// made. A loop carrying SOME of the schedule is the half-built one, and
    /// that is the case the loud answer exists for — unless the only thing
    /// missing is the basis itself, which is the shape a declared, never
    /// checked-in loop takes and not a defect. See [`Due::NotYetOpened`].
    ///
    /// **Never reached over none of the schedule** — [`owed`] screens that
    /// through [`Carrier::interface`] before calling here, so this is the
    /// half-built and the whole-built cases only.
    fn due(&self, fields: &BTreeMap<String, String>) -> Due {
        match schedule_of(fields) {
            Ok(schedule) => Due::On(schedule.due_on()),
            // **The one key a check-in derives, and only when nobody wrote
            // it.** The same distinction `opens_the_loop` draws: a basis that
            // is present and unreadable is a value to correct, not one this
            // reads as merely unopened.
            Err(why) if why.key == COUNTS_FROM && why.held.is_none() => Due::NotYetOpened,
            Err(_) => Due::Unreadable,
        }
    }

    /// **The keys a loop lacks or holds unreadably**, each of the three the
    /// schedule needs asked on its own so the answer is every one and not only
    /// the first. A held snooze day that will not parse is named too, when it
    /// is the only thing in the way.
    fn unreadable_because(&self, fields: &BTreeMap<String, String>) -> Option<Unreadable> {
        if !matches!(self.due(fields), Due::Unreadable) {
            return None;
        }
        let mut why = Unreadable::default();
        let mut note = |failed: Result<(), NotSchedulable>| {
            if let Err(not) = failed {
                if not.held.is_none() {
                    why.lacks.push(not.key);
                } else {
                    why.will_not_parse.push(not.key);
                }
            }
        };
        // The schedule stops at the first key it cannot read, and a loop with no
        // cadence usually lacks its basis as well: the basis is asked on its own
        // so the answer is every key and not only the first.
        let first = schedule_of(fields).map(|_| ());
        let stopped_at = first.as_ref().err().map(|not| not.key);
        note(first);
        if stopped_at != Some(COUNTS_FROM) {
            note(read(fields, COUNTS_FROM, &[], |held| held.parse::<Date>().ok()).map(|_| ()));
        }
        if why.lacks.is_empty()
            && why.will_not_parse.is_empty()
            && let Err(not) = schedule_of(fields)
        {
            why.will_not_parse.push(not.key);
        }
        Some(why)
    }
}

/// **The day a thing runs out** — a supply, a subscription, a membership,
/// whatever a caller names it on. One key, one date: there is no cadence and
/// no policy here, because running out is not a loop that repeats on its own.
pub const RUNS_OUT: &str = "runs_out";

/// **The runs-out carrier**: a thing falls due the day it names as the day it
/// runs out.
pub struct RunsOut;

impl Carrier for RunsOut {
    fn interface(&self) -> types::DeclaredType {
        types::DeclaredType::new(
            "runs-out",
            vec![types::Field::new(RUNS_OUT, types::ValueType::Date)],
        )
    }

    /// **How it ended decides whether the day still counts**, so a write that
    /// names only that can move the due moment.
    fn also_reads(&self) -> &'static [&'static str] {
        &[ENDED]
    }

    /// **A thing that ran out and was dealt with keeps its day**: ending it is
    /// how it stops falling due while `runs_out` stays on it. Any word ends it.
    fn ending(&self) -> Option<Ending> {
        Some(open_ending())
    }

    /// **A parse failure is loud, never silent** — the same shape every other
    /// carrier in this file takes: a thing holding this key at all is this
    /// carrier's business, and a value that will not parse is a defect to
    /// report rather than a reason to look away. **An ended thing owes
    /// nothing**, and the day stays where it was written.
    fn due(&self, fields: &BTreeMap<String, String>) -> Due {
        due_on_a_named_day(fields, RUNS_OUT)
    }
}

/// **The day a decision has to be made by** — a project, a plan, an offer
/// with a window. Same shape as [`RUNS_OUT`]: one key, one date, no cadence.
pub const DECIDE_BY: &str = "decide_by";

/// **The decide-by carrier**: a thing falls due the day it names as the day
/// a decision is needed.
pub struct DecideBy;

impl Carrier for DecideBy {
    fn interface(&self) -> types::DeclaredType {
        types::DeclaredType::new(
            "decide-by",
            vec![types::Field::new(DECIDE_BY, types::ValueType::Date)],
        )
    }

    /// **How it ended decides whether the day still counts**, as for a thing
    /// that runs out.
    fn also_reads(&self) -> &'static [&'static str] {
        &[ENDED]
    }

    /// **A decision made keeps its day**: ending it is how it stops falling due
    /// while `decide_by` stays on it. Any word ends it.
    fn ending(&self) -> Option<Ending> {
        Some(open_ending())
    }

    /// **An ended decision owes nothing**, and the day stays where it was
    /// written.
    fn due(&self, fields: &BTreeMap<String, String>) -> Due {
        due_on_a_named_day(fields, DECIDE_BY)
    }
}

/// **The day a promise has to be kept by.** One key, one date: a promise has
/// no cadence and no policy, and nothing here is arithmetic.
pub const PROMISED_BY: &str = "promised_by";

/// **What a promise is about**, when there is something to point at.
pub const REGARDING: &str = "regarding";

/// **How a promise ended**, one of [`PromiseEnd`]'s words. A promise carrying
/// none is open.
pub const ENDED: &str = "ended";

/// **When a thing that names its own day falls due.** An ended thing owes nothing,
/// and a day that will not parse is reported as unreadable.
fn due_on_a_named_day(fields: &BTreeMap<String, String>, key: &str) -> Due {
    if has_ended(fields) {
        return Due::Never;
    }
    match fields.get(key).map(|held| held.trim().parse()) {
        Some(Ok(day)) => Due::On(day),
        Some(Err(_)) => Due::Unreadable,
        None => Due::Never,
    }
}

/// **Whether a thing carries an ending word.** Any non-empty value counts, the
/// way a promise's does.
fn has_ended(fields: &BTreeMap<String, String>) -> bool {
    fields
        .get(ENDED)
        .is_some_and(|held| !held.trim().is_empty())
}

/// **The ending of a carrier whose day is optional** (a thing that runs out, a
/// decision): any word ends it, and these are the examples a refusal gives.
fn open_ending() -> Ending {
    Ending {
        key: ENDED,
        words: vec!["kept", "renewed", "replaced", "cancelled"],
        any_word: true,
    }
}

/// **The three ways a promise ends, told apart afterwards.** It was kept
/// (`delivered`), it was let go by the one it was made to or by the one who
/// made it (`withdrawn`), or something happened that made it moot
/// (`overtaken`). Which of them it was is the question asked later — *which
/// did I keep* is not *which stopped mattering* — so the record says which
/// rather than saying only that it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromiseEnd {
    /// It was kept.
    Delivered,
    /// It was let go.
    Withdrawn,
    /// It was made moot by something else.
    Overtaken,
}

impl PromiseEnd {
    /// Every way a promise ends, for the key that holds one.
    pub const ALL: [PromiseEnd; 3] = [
        PromiseEnd::Delivered,
        PromiseEnd::Withdrawn,
        PromiseEnd::Overtaken,
    ];

    /// The word the key holds.
    pub fn as_token(self) -> &'static str {
        match self {
            PromiseEnd::Delivered => "delivered",
            PromiseEnd::Withdrawn => "withdrawn",
            PromiseEnd::Overtaken => "overtaken",
        }
    }
}

/// **The promise carrier**: a promise falls due the day it names, until it
/// ends.
pub struct Promises;

impl Carrier for Promises {
    fn interface(&self) -> types::DeclaredType {
        types::DeclaredType::new(
            "promised-by",
            vec![types::Field::new(PROMISED_BY, types::ValueType::Date)],
        )
    }

    /// **How it ended decides whether the day still counts**, so a write that
    /// names only that can move the due moment.
    fn also_reads(&self) -> &'static [&'static str] {
        &[ENDED]
    }

    /// **A promise keeps its day** (its kind requires it), so ending it is how
    /// it stops falling due.
    fn ending(&self) -> Option<Ending> {
        Some(Ending {
            key: ENDED,
            words: PromiseEnd::ALL.map(PromiseEnd::as_token).to_vec(),
            any_word: false,
        })
    }

    /// **An ended promise owes nothing**, whichever way it ended, and the
    /// stored due moment is taken off with it — the read finds what is owed by
    /// that key, so ending is a write the same mover already handles. **An
    /// open one with a day that will not parse is loud**, as every carrier's
    /// is: a thing holding the key at all is this carrier's business.
    fn due(&self, fields: &BTreeMap<String, String>) -> Due {
        due_on_a_named_day(fields, PROMISED_BY)
    }
}

/// **The carrier that answers for these fields**, the first whose interface
/// they match. Every question about which carrier owns a thing is put here, so
/// no two readers can pick different ones.
fn carrier_answering<'a>(
    carriers: &[&'a dyn Carrier],
    fields: &BTreeMap<String, String>,
) -> Option<&'a dyn Carrier> {
    carriers
        .iter()
        .copied()
        .find(|carrier| carrier.interface().matched_by(fields).is_some())
}

/// **What is owed, over any carrier.** The read hands a thing's folded fields;
/// a carrier is found by which of them it structurally answers to, never by
/// what kind produced them, and a thing no carrier's interface matches owes
/// nothing.
pub fn owed(carriers: &[&dyn Carrier], fields: &BTreeMap<String, String>) -> Due {
    carrier_answering(carriers, fields)
        .map(|carrier| carrier.due(fields))
        .unwrap_or(Due::Never)
}

/// **Why the carrier that answers for these fields cannot say when the thing
/// falls due**, when it answers [`Due::Unreadable`] and can say why.
pub fn unreadable_because(
    carriers: &[&dyn Carrier],
    fields: &BTreeMap<String, String>,
) -> Option<Unreadable> {
    carrier_answering(carriers, fields).and_then(|carrier| carrier.unreadable_because(fields))
}

/// **What a thing of this kind owes, and why it owes nothing when it owes
/// nothing.** This is the one place that decides a finished work item or project
/// owes nothing whatever its dates say; [`owed_as`] and every reader of the
/// reason go through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owes {
    /// A finished work item or project, or a thing whose carrier reads `ended`.
    /// Its date stays on the record; it is no longer asked for.
    Finished,
    /// Anything else owes what its carrier says.
    Due(Due),
}

/// **What a thing of this kind owes**: [`Owes::Finished`] for a finished work
/// item or project and for a thing its carrier reads as ended, and [`owed`] for
/// every other thing.
pub fn owes_as(
    kind: &str,
    carriers: &[&dyn Carrier],
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
) -> Owes {
    if completion_with(kind, fields, instance, carriers) == Completion::Met {
        return Owes::Finished;
    }
    Owes::Due(owed(carriers, fields))
}

/// **Whether a carrier that can end these fields holds its ending word.**
/// `None` when no carrier that can be ended answers for them: such a thing has
/// no ending to hold, so it stays a thing with nothing that falls due. A carrier
/// that holds its ending word has finished with the thing, whatever day it still
/// holds.
pub fn ending_held(carriers: &[&dyn Carrier], fields: &BTreeMap<String, String>) -> Option<bool> {
    carrier_answering(carriers, fields)
        .is_some_and(|carrier| carrier.ending().is_some())
        .then(|| has_ended(fields))
}

/// **What is owed by a thing of this kind**: [`owed`], except that a finished
/// work item or project owes nothing ([`owes_as`]).
pub fn owed_as(
    kind: &str,
    carriers: &[&dyn Carrier],
    fields: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
) -> Due {
    match owes_as(kind, carriers, fields, instance) {
        Owes::Finished => Due::Never,
        Owes::Due(due) => due,
    }
}

/// **Whether the day a thing falls due is jojobot's own arithmetic**, read off
/// the carrier that answers for these fields. A thing no carrier answers for
/// derives nothing.
pub fn due_is_derived(carriers: &[&dyn Carrier], fields: &BTreeMap<String, String>) -> bool {
    carrier_answering(carriers, fields).is_some_and(|carrier| carrier.derives_due())
}

/// **The keys each carrier's interface names, one group per carrier, in the
/// order the carriers are asked.** What a thing carries to fall due is read off
/// the carriers and nowhere else, so every text that says which keys those are
/// is built from this and never typed.
pub fn due_key_groups(carriers: &[&dyn Carrier]) -> Vec<Vec<String>> {
    carriers
        .iter()
        .map(|carrier| {
            carrier
                .interface()
                .fields
                .into_iter()
                .map(|field| field.key)
                .collect()
        })
        .collect()
}

/// **What each carrier reads beyond its interface, in carrier order, and
/// whether reading it ends the owing.** One entry per carrier, aligned with
/// [`due_key_groups`]: the words it reads that set no day, each with `true`
/// when the carrier names that word as its way to end.
pub fn due_group_reads(carriers: &[&dyn Carrier]) -> Vec<Vec<(String, bool)>> {
    let setting = due_keys(carriers);
    carriers
        .iter()
        .map(|carrier| {
            let ending = carrier.ending().map(|ending| ending.key);
            carrier
                .also_reads()
                .iter()
                .filter(|key| !setting.iter().any(|set| set == **key))
                .map(|key| ((*key).to_string(), ending == Some(*key)))
                .collect()
        })
        .collect()
}

/// **Every key that makes a thing fall due**, once each, in carrier order.
pub fn due_keys(carriers: &[&dyn Carrier]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for key in due_key_groups(carriers).into_iter().flatten() {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// The carriers this build ships.
pub fn shipped() -> Vec<Box<dyn Carrier>> {
    vec![
        Box::new(Rhythms),
        Box::new(RunsOut),
        Box::new(DecideBy),
        Box::new(Promises),
    ]
}

/// **What a write does to [`DUE_ON`]: move it, remove it, or leave it.**
///
/// The mover used to answer with `Option<Date>` alone, which can only ever
/// say "here is a new date" — there was no way to say "take the stale one
/// off". A write that clears the schedule a due moment was computed from
/// needs the third answer, or the old date survives, unread by the schedule
/// that produced it and misleading to anything that trusts the stored field
/// directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueMove {
    /// This write does not touch [`DUE_ON`].
    Unchanged,
    /// Store this as the new due moment.
    Set(Date),
    /// The carrier no longer has an answer of [`Due::On`] for this thing,
    /// and a value is stored — take it off.
    Cleared,
}

/// **What [`DUE_ON`] should become, when a write could move it.**
///
/// `projected` is the thing's fields as they will read once the write in
/// progress lands — the caller's job, not this function's, since only the
/// caller knows which keys a write adds and which it clears. `existing` is
/// what [`DUE_ON`] already holds, read before the write, so this answers
/// "did it MOVE" rather than "what is it now": a write that leaves the due
/// moment exactly where it was has nothing to add to the record it is
/// already part of.
///
/// **[`Due::On`] stores its own day, and [`Due::Unreadable`] stores `today`**, the
/// day of the write that is making the thing late, so the owed read can find it:
/// it selects on [`DUE_ON`], and a thing with no value there would never be
/// asked whether it is overdue. `Never` and `NotYetOpened` have no date to give
/// — [`DueMove::Cleared`] when [`DUE_ON`] holds a value from before,
/// [`DueMove::Unchanged`] when it does not, so a write never merges a bogus
/// date in and never leaves a stale one behind either.
pub fn moved_due_moment(
    carriers: &[&dyn Carrier],
    existing: Option<Date>,
    projected: &BTreeMap<String, String>,
    today: Date,
) -> DueMove {
    match owed(carriers, projected) {
        Due::On(day) if Some(day) != existing => DueMove::Set(day),
        Due::On(_) => DueMove::Unchanged,
        Due::Unreadable if Some(today) != existing => DueMove::Set(today),
        Due::Unreadable => DueMove::Unchanged,
        _ if existing.is_some() => DueMove::Cleared,
        _ => DueMove::Unchanged,
    }
}

/// **[`moved_due_moment`], for a thing of this kind.** A finished work item or
/// project owes nothing, so its stored moment is taken off when it holds one
/// and put back by the write that moves it out of `done`. A write that finishes
/// nothing takes a stored moment off only when a carrier answered for the thing
/// before the write (`held`).
pub fn moved_due_moment_as(
    kind: &str,
    carriers: &[&dyn Carrier],
    existing: Option<Date>,
    held: &BTreeMap<String, String>,
    projected: &BTreeMap<String, String>,
    instance: &BTreeMap<String, String>,
    today: Date,
) -> DueMove {
    if completion::status_met(kind, projected, instance) {
        return match existing {
            Some(_) => DueMove::Cleared,
            None => DueMove::Unchanged,
        };
    }
    match moved_due_moment(carriers, existing, projected, today) {
        // **The day an unreadable schedule became so is stamped once.** A thing
        // that was unreadable before this write and still is already holds that
        // day, and restamping it with today would reset the days it has been
        // overdue at every later write.
        DueMove::Set(_)
            if existing.is_some()
                && matches!(owed(carriers, held), Due::Unreadable)
                && matches!(owed(carriers, projected), Due::Unreadable) =>
        {
            DueMove::Unchanged
        }
        // **A stored moment is cleared here only when a carrier used to answer
        // for it.** `held` is the thing as it stood before the write. With no
        // carrier answering then, the date is a leftover of a write the old code
        // allowed, nothing derived it, and a write that finishes nothing has no
        // reason to erase it.
        DueMove::Cleared if carrier_answering(carriers, held).is_none() => DueMove::Unchanged,
        moved => moved,
    }
}

/// **Whether the unread words could change what this thing owes**: a work item or a project
/// whose status is a word the shipped five do not name, which the instance may map to `done`.
/// A shipped word means itself whatever the instance maps.
pub fn unread_mapping_could_decide(kind: &str, fields: &BTreeMap<String, String>) -> bool {
    crate::memory::kinds::holds_columns(kind)
        && fields
            .get(crate::memory::kinds::STATUS)
            .is_some_and(|word| crate::memory::kinds::meaning_of(word, &BTreeMap::new()).is_none())
}

/// **[`moved_due_moment_as`] with the instance's words unread** (rule 130, rule 598). `Some` is
/// the answer the words could not change, the one the readable path gives. `None` says the
/// thing's status is a word the instance may have mapped, so whether it is finished is not
/// known: the caller stores no day and takes none off.
pub fn moved_due_moment_under_unread_mapping(
    kind: &str,
    carriers: &[&dyn Carrier],
    existing: Option<Date>,
    held: &BTreeMap<String, String>,
    projected: &BTreeMap<String, String>,
    today: Date,
) -> Option<DueMove> {
    if unread_mapping_could_decide(kind, projected) {
        return None;
    }
    Some(moved_due_moment_as(
        kind,
        carriers,
        existing,
        held,
        projected,
        &BTreeMap::new(),
        today,
    ))
}

/// **What a write leaves behind when it clears part of a rhythm's
/// schedule.**
///
/// Clearing [`CADENCE_DAYS`] and [`ADVANCES_FROM`] together is a legal write,
/// and either one alone is refused, so the schedule is switched off in one
/// call. That still leaves [`COUNTS_FROM`] behind, and on its own it does not
/// quiet the loop; a calendar loop a check-in has anchored also holds
/// [`ANCHORED_ON`] and may hold [`SNOOZED_UNTIL`], which are named too. A loop
/// written before that refusal can still hold half a
/// schedule, and clearing the rest of it reaches here as well. Every combination of
/// the three schedule keys except the empty one and the
/// [`Due::NotYetOpened`] shape (`CADENCE_DAYS` and `ADVANCES_FROM` alone)
/// reads [`Due::Unreadable`]: loud, and overdue from the day of the write. A
/// caller who cleared one key meaning to switch the loop off has just made
/// it shout instead, and nothing about an ordinary write's own receipt says
/// so on its own.
///
/// **Only [`CADENCE_DAYS`] and [`ADVANCES_FROM`] trigger this.** Clearing
/// [`COUNTS_FROM`] alone already reads [`Due::NotYetOpened`] — the correct,
/// quiet shape a declared, not-yet-opened loop takes — and flagging it would
/// be noise about a state that is already right.
///
/// `cleared` is the keys this write took off; `current` is the thing's
/// fields as they read once the write has landed. The schedule keys still on
/// the thing come back in a fixed order, so a message built from them reads
/// the same way every time — or `None`, when this write did not touch a
/// trigger key, or when it cleared the whole schedule and the thing already
/// reads quiet.
pub fn half_cleared_schedule(
    cleared: &[String],
    current: &BTreeMap<String, String>,
) -> Option<Vec<&'static str>> {
    let cleared_a_trigger_key = cleared
        .iter()
        .any(|key| key == CADENCE_DAYS || key == ADVANCES_FROM || key == RRULE);
    if !cleared_a_trigger_key {
        return None;
    }
    let remaining: Vec<&'static str> = [
        CADENCE_DAYS,
        RRULE,
        ADVANCES_FROM,
        COUNTS_FROM,
        ANCHORED_ON,
        SNOOZED_UNTIL,
    ]
    .into_iter()
    .filter(|key| current.contains_key(*key))
    .collect();
    if remaining.is_empty() {
        return None;
    }
    // A schedule that still reads, or that only lacks a basis a check-in will
    // derive, is not left shouting: a policy cleared from a cadence falls back
    // to the cadence's default.
    match schedule_of(current) {
        Ok(_) => None,
        Err(why) if why.key == COUNTS_FROM && why.held.is_none() => None,
        Err(_) => Some(remaining),
    }
}

/// **Whether a write leaves a rhythm holding `advances_from` and no cadence.**
///
/// `advances_from` says which date a cycle counts from, and with neither a
/// number of days nor a calendar rule there is no cycle. A loop already
/// holding half a schedule stays repairable: only a write that touches one of
/// the keys is asked. A loop holding neither key has no schedule at all, and
/// clearing both in one write is how a schedule is switched off. **A cadence
/// without `advances_from` is a whole schedule**: the policy defaults, see
/// [`Cadence::default_advances_from`].
pub fn leaves_advances_from_without_a_cadence(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> bool {
    let held = |fields: &BTreeMap<String, String>, key: &str| {
        fields
            .get(key)
            .is_some_and(|value| !value.trim().is_empty())
    };
    let touched = before.get(CADENCE_DAYS) != after.get(CADENCE_DAYS)
        || before.get(RRULE) != after.get(RRULE)
        || before.get(ADVANCES_FROM) != after.get(ADVANCES_FROM);
    touched && held(after, ADVANCES_FROM) && !held(after, CADENCE_DAYS) && !held(after, RRULE)
}

/// **Whether a write leaves a rhythm holding two cadences**, a number of days
/// and a calendar rule. A rhythm repeats one way. Asked only of a write that
/// touches one of the two keys, so a loop that already holds both stays
/// repairable.
pub fn leaves_two_cadences(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> bool {
    let held = |fields: &BTreeMap<String, String>, key: &str| {
        fields
            .get(key)
            .is_some_and(|value| !value.trim().is_empty())
    };
    let touched = before.get(CADENCE_DAYS) != after.get(CADENCE_DAYS)
        || before.get(RRULE) != after.get(RRULE);
    touched && held(after, CADENCE_DAYS) && held(after, RRULE)
}

/// **The refusal a calendar rule earns when it is set, or when the day it runs
/// from is set**, or nothing when it is a rule a rhythm can carry from that day.
/// Asked only of a write that changes the rule or that day, so a stored rule
/// that predates a stricter reading stays repairable by a write that touches
/// neither.
pub fn refuses_a_rule(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Option<crate::recurrence::RuleRefused> {
    let rule = after
        .get(RRULE)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())?;
    let runs_from = |fields: &BTreeMap<String, String>| {
        fields
            .get(rule_anchor_key(fields))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    if before.get(RRULE) == after.get(RRULE) && runs_from(before) == runs_from(after) {
        return None;
    }
    // **Against the day the rule will run from, where the loop has one.** The same
    // constructor `schedule_of` anchors with: a rule that cannot recur from that
    // day would be accepted here and read back as unreadable. A loop with no day
    // yet is asked the fixed question.
    match after
        .get(rule_anchor_key(after))
        .and_then(|held| held.trim().parse::<Date>().ok())
    {
        Some(anchor) => crate::recurrence::Recurrence::new(rule, anchor).err(),
        None => crate::recurrence::Recurrence::check(rule).err(),
    }
}

/// **Whether this check-in is the one that opens the loop.**
///
/// Only the basis is ever derived, and only when nobody has written one: the
/// cadence and the policy are declarations no check-in can make for itself,
/// and a basis that is present and unreadable is a value to correct rather
/// than one to overrule.
///
/// **A snooze cannot open a loop.** It is defined as the outcome that leaves
/// the schedule where it was, and on a loop with no basis there is no schedule
/// to leave anywhere — so the one property that separates the three outcomes
/// is what decides this, rather than a rule of its own.
fn opens_the_loop(why: &NotSchedulable, outcome: Outcome) -> bool {
    why.key == COUNTS_FROM && why.held.is_none() && outcome.consumes_the_cycle()
}

/// **Why a snooze check-in was refused over its day**, and each carries the way
/// forward in its sentence. A snooze with no day is a promise to come back that
/// nothing can keep, so the day is never defaulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnoozeDayRefused {
    /// A snooze that names no day, or a blank one. Carries the day of the
    /// check-in, which the refusal names so it can be followed without knowing it.
    Missing {
        /// The day of the check-in.
        on: Date,
    },
    /// A day that does not read as `YYYY-MM-DD`.
    Unreadable {
        /// What was sent.
        held: String,
        /// The day of the check-in.
        on: Date,
    },
    /// A day that is not after the day of the check-in itself.
    NotAfter {
        /// The day sent.
        day: Date,
        /// The day of the check-in.
        on: Date,
    },
    /// A snooze day sent with a `ran` or `skipped` check-in.
    NotASnooze,
}

impl std::fmt::Display for SnoozeDayRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnoozeDayRefused::Missing { on } => write!(
                f,
                "a snooze names the day it lasts until, and this one names none. Send the check-in \
                 again with '{SNOOZED_UNTIL}' in sets, as a day after this check-in's own, \
                 which is {on}, YYYY-MM-DD"
            ),
            SnoozeDayRefused::Unreadable { held, on } => write!(
                f,
                "'{SNOOZED_UNTIL}' holds '{held}', which is not a day. Send it as YYYY-MM-DD, a \
                 day after this check-in's own, which is {on}"
            ),
            SnoozeDayRefused::NotAfter { day, on } => write!(
                f,
                "'{SNOOZED_UNTIL}' is {day}, and a snooze lasts until a day after the \
                 check-in's own, which is {on}. Send a later day, or check in with 'ran' or \
                 'skipped' if the loop is not being put off"
            ),
            SnoozeDayRefused::NotASnooze => write!(
                f,
                "'{SNOOZED_UNTIL}' belongs to a snoozed check-in, and this check-in consumes the \
                 cycle, which ends any snooze the loop is under. Send this check-in without \
                 that key, or send 'snoozed' as the outcome"
            ),
        }
    }
}

/// **The day a check-in's snooze lasts until, read from what the caller
/// sent**, or the reason it cannot be.
///
/// `sent` is the caller's own value and never the folded one: a day held from
/// an earlier snooze must not satisfy a snooze that names none. `Ok(None)` is a
/// consuming check-in that sent no day, which is the ordinary case.
pub fn snooze_day_of(
    outcome: Outcome,
    sent: Option<&str>,
    on: Date,
) -> Result<Option<Date>, SnoozeDayRefused> {
    let sent = sent.map(str::trim).filter(|held| !held.is_empty());
    if outcome.consumes_the_cycle() {
        return match sent {
            None => Ok(None),
            Some(_) => Err(SnoozeDayRefused::NotASnooze),
        };
    }
    let held = sent.ok_or(SnoozeDayRefused::Missing { on })?;
    let day: Date = held.parse().map_err(|_| SnoozeDayRefused::Unreadable {
        held: held.to_string(),
        on,
    })?;
    if day <= on {
        return Err(SnoozeDayRefused::NotAfter { day, on });
    }
    Ok(Some(day))
}

/// **Whether a loop's held snooze day is in force**, and the day, for a reader
/// of the bare fields. The key stays in the record after a ran or skipped
/// check-in, because no write can take a key off a loop, and nothing in the
/// fields tells a live snooze from a spent one except the outcome.
///
/// `None` when the loop holds no snooze day at all, a blank one included.
pub fn snooze_standing(fields: &BTreeMap<String, String>) -> Option<SnoozeStanding> {
    let until = fields
        .get(SNOOZED_UNTIL)
        .map(|held| held.trim())
        .filter(|held| !held.is_empty())?;
    let in_force = fields
        .get(OUTCOME)
        .is_some_and(|held| Outcome::of_token(held) == Some(Outcome::Snoozed));
    Some(SnoozeStanding {
        until: until.to_string(),
        in_force,
    })
}

/// A held snooze day and whether it is in force. See [`snooze_standing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnoozeStanding {
    /// The day as held, unparsed: a reader is told what the record says.
    pub until: String,
    /// Whether the loop's last check-in is the snooze that named it.
    pub in_force: bool,
}

/// **What a check-in writes**, given what the rhythm holds now.
///
/// The caller supplies the outcome and the day; everything else is arithmetic
/// this module owns, because a caller doing it by hand is a caller who can get
/// it wrong once and never find out. Returns the fields the check-in record
/// carries — which are also, folded onto the thing, the rhythm's new state.
///
/// **The first cycle rests on a derivation like every later one.** A loop that
/// holds a cadence and a policy but no basis is opened by this check-in, and
/// the basis is the check-in's own date. Without that, opening a loop meant
/// typing the basis by hand — the one move [`COUNTS_FROM`] exists to keep away
/// from callers — because a check-in was refused until a basis it could have
/// supplied was already there.
///
/// **The opening basis is the check-in's date under either policy**, and it is
/// not run through [`Schedule::after`]. [`AdvancesFrom`] chooses between the
/// day a cycle fell due and the day the check-in happened; on an opening
/// check-in no cycle has ever fallen due, so there is nothing for it to choose
/// between and a due date to advance from does not exist.
pub fn check_in(
    fields: &BTreeMap<String, String>,
    outcome: Outcome,
    on: Date,
) -> Result<BTreeMap<String, String>, NotSchedulable> {
    let mut written = BTreeMap::new();
    written.insert(OUTCOME.to_string(), outcome.as_token().to_string());
    written.insert(LAST_CHECK_IN.to_string(), on.to_string());
    match schedule_of(fields) {
        Ok(schedule) => {
            let moved = schedule.after(outcome, on);
            // **A snooze writes no date the schedule reads.** Writing the
            // unchanged value would be indistinguishable in the fold from a
            // cycle that advanced onto the same day, and it would put a write
            // in the key's history that nothing did.
            // **A consuming check-in spends a live snooze day**, and the outcome
            // it writes is what does it. The stored due moment is recomputed
            // only by a write naming a key the loop carrier watches, which
            // `outcome` is not, so the basis is written even when it did not
            // move: a day held back by a snooze must come off the due moment.
            let spends_a_snooze = schedule.snoozed_until.is_some() && moved.snoozed_until.is_none();
            if moved.counts_from != schedule.counts_from || spends_a_snooze {
                written.insert(COUNTS_FROM.to_string(), moved.counts_from.to_string());
            }
            // **A calendar rule is anchored once.** A loop that reached here with
            // no anchor reads its basis as one, and the first check-in keeps that
            // day, so a later basis never moves the rule's phase.
            if let Cadence::Rule(rule) = &schedule.cadence
                && fields
                    .get(ANCHORED_ON)
                    .is_none_or(|held| held.trim().is_empty())
            {
                written.insert(ANCHORED_ON.to_string(), rule.anchor().to_string());
            }
        }
        Err(why) if opens_the_loop(&why, outcome) => {
            written.insert(COUNTS_FROM.to_string(), on.to_string());
            // The day a calendar rule is opened is the day its calendar starts.
            if fields
                .get(RRULE)
                .is_some_and(|held| !held.trim().is_empty())
                && fields
                    .get(ANCHORED_ON)
                    .is_none_or(|held| held.trim().is_empty())
            {
                written.insert(ANCHORED_ON.to_string(), on.to_string());
            }
        }
        // **The complement of [`opens_the_loop`], and it is read off the same
        // predicate rather than restated.** Reaching here with the basis
        // simply absent means the outcome is the only reason it was not
        // opened, so the refusal says that instead of naming a key to capture.
        Err(mut why) => {
            why.a_consuming_outcome_would_open_it = why.key == COUNTS_FROM && why.held.is_none();
            return Err(why);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    /// **A rhythm says how it repeats the way its schedule reads it**: a number of
    /// days, or a calendar rule in words, without needing a basis. A loop with no
    /// cadence, with two, or with one that cannot be read says nothing.
    #[test]
    fn a_rhythm_says_how_it_repeats_the_way_its_schedule_reads_it() {
        let held = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        for (fields, said) in [
            (held(&[("cadence_days", "7")]), Some("every 7 days")),
            (
                held(&[("rrule", "FREQ=MONTHLY;BYMONTHDAY=1")]),
                Some("on day 1 of every month"),
            ),
            (held(&[("cadence_days", "weekly")]), None),
            (held(&[("cadence_days", "0")]), None),
            (held(&[("rrule", "often")]), None),
            (
                held(&[("cadence_days", "7"), ("rrule", "FREQ=DAILY")]),
                None,
            ),
            (held(&[("last_check_in", "2026-03-01")]), None),
        ] {
            assert_eq!(cadence_in_words(&fields).as_deref(), said, "{fields:?}");
        }
    }

    use super::*;
    use jiff::civil::date;

    /// A rhythm that holds a whole schedule, as its fields fold to.
    fn weekly(counts_from: Date, advances_from: AdvancesFrom) -> BTreeMap<String, String> {
        [
            (CADENCE_DAYS.to_string(), "7".to_string()),
            (
                ADVANCES_FROM.to_string(),
                advances_from.as_token().to_string(),
            ),
            (COUNTS_FROM.to_string(), counts_from.to_string()),
        ]
        .into_iter()
        .collect()
    }

    /// **The day it falls due is a day it is due**, and the day before is not.
    /// The boundary is the whole of the read, so it is asserted from both
    /// sides: a comparison off by one day answers every other case correctly.
    #[test]
    fn a_rhythm_is_overdue_from_the_day_it_falls_due() {
        let fields = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let schedule = schedule_of(&fields).expect("a whole schedule reads");
        assert_eq!(schedule.due_on(), date(2026, 8, 8));

        assert!(
            !Rhythms.due(&fields).owed_on(date(2026, 8, 7)),
            "the day before is not"
        );
        assert!(
            Rhythms.due(&fields).owed_on(date(2026, 8, 8)),
            "the day itself is"
        );
        assert!(
            Rhythms.due(&fields).owed_on(date(2026, 8, 20)),
            "and every day after"
        );
    }

    /// **The two choices part company on a late check-in, and only then.**
    ///
    /// Both arms from one starting schedule, because the pair is the point: a
    /// build that ignored `advances_from` altogether passes either assertion
    /// alone.
    #[test]
    fn a_late_check_in_advances_from_the_date_the_rhythm_names() {
        let late = date(2026, 8, 12);

        // Due on the 8th, checked in on the 12th. From the due date, the next
        // one is a cadence after the 8th and the loop keeps its day.
        let from_due = weekly(date(2026, 8, 1), AdvancesFrom::DueDate);
        let moved = schedule_of(&from_due)
            .expect("a whole schedule reads")
            .after(Outcome::Ran, late);
        assert_eq!(moved.counts_from, date(2026, 8, 8));
        assert_eq!(moved.due_on(), date(2026, 8, 15));

        // The same check-in, from the day it happened: the schedule drifts, and
        // the next one is a whole cadence away from the doing.
        let from_check_in = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let moved = schedule_of(&from_check_in)
            .expect("a whole schedule reads")
            .after(Outcome::Ran, late);
        assert_eq!(moved.counts_from, late);
        assert_eq!(moved.due_on(), date(2026, 8, 19));
    }

    /// **The failure the no-default exists to prevent, reproduced.**
    ///
    /// A rhythm months behind, checked in today, advancing from the due date:
    /// the next cycle lands in the past, so the check-in that was meant to
    /// settle it re-arms it instead. Nothing here is broken — this is what the
    /// caller asked for — and it is why the choice cannot be guessed on their
    /// behalf.
    #[test]
    fn advancing_from_a_long_past_due_date_leaves_the_rhythm_still_overdue() {
        let fields = weekly(date(2026, 5, 1), AdvancesFrom::DueDate);
        let today = date(2026, 8, 18);
        assert!(Rhythms.due(&fields).owed_on(today), "it starts overdue");

        let moved = schedule_of(&fields)
            .expect("a whole schedule reads")
            .after(Outcome::Ran, today);
        assert!(
            moved.overdue_on(today),
            "and a check-in that advances from the due date leaves it overdue: {moved:?}",
        );

        // The other choice settles it in one, which is what makes the pair a
        // decision rather than a formality.
        let drifting = weekly(date(2026, 5, 1), AdvancesFrom::CheckInDate);
        assert!(
            !schedule_of(&drifting)
                .expect("a whole schedule reads")
                .after(Outcome::Ran, today)
                .overdue_on(today),
            "advancing from the check-in date clears it",
        );
    }

    /// A weekly rhythm counting from the 1st, whose last check-in was a snooze
    /// until `until`.
    fn snoozed_until(until: &str) -> BTreeMap<String, String> {
        let mut fields = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        fields.insert(OUTCOME.to_string(), Outcome::Snoozed.as_token().to_string());
        fields.insert(SNOOZED_UNTIL.to_string(), until.to_string());
        fields
    }

    /// **A snoozed loop falls due on the later of its own day and the snooze
    /// day.** Both sides of the boundary, and both orders of the two days: a
    /// build that always took the snooze day would pull a loop forward when the
    /// snooze names a day before it was due anyway.
    #[test]
    fn a_snoozed_loop_falls_due_on_the_later_of_its_own_day_and_the_snooze_day() {
        // Due on the 8th, snoozed until the 20th.
        let later = snoozed_until("2026-08-20");
        assert_eq!(Rhythms.due(&later), Due::On(date(2026, 8, 20)));
        assert!(
            !Rhythms.due(&later).owed_on(date(2026, 8, 19)),
            "the day before the snooze day it is not owed, though its own day passed"
        );
        assert!(
            Rhythms.due(&later).owed_on(date(2026, 8, 20)),
            "on the snooze day it is owed"
        );

        // Due on the 8th, snoozed until the 5th: the snooze never brings it
        // forward and never pushes it back.
        let earlier = snoozed_until("2026-08-05");
        assert_eq!(Rhythms.due(&earlier), Due::On(date(2026, 8, 8)));
    }

    /// **A snooze day that is blank is no snooze.** The reader treats a blank
    /// value as a key nobody wrote.
    #[test]
    fn a_blank_snooze_day_is_no_snooze() {
        let blank = snoozed_until("  ");
        assert_eq!(Rhythms.due(&blank), Due::On(date(2026, 8, 8)));
    }

    /// **A snooze day that does not read as a date is loud**, as every unread
    /// key of a schedule is: a quiet fallback would owe the loop on its own day
    /// while the record says it was put off.
    #[test]
    fn an_unreadable_snooze_day_is_loud() {
        let garbled = snoozed_until("after lunch");
        assert_eq!(Rhythms.due(&garbled), Due::Unreadable);
    }

    /// **The next cycle counts from the loop's own due day, never from the
    /// snooze day.** Under the due-date policy a run after a snooze must land
    /// the loop back on its own cadence; counting from the snooze day would
    /// make the snooze move the schedule, which the outcome is defined not to.
    #[test]
    fn a_run_after_a_snooze_counts_from_the_loops_own_due_day() {
        let mut fields = snoozed_until("2026-08-20");
        fields.insert(
            ADVANCES_FROM.to_string(),
            AdvancesFrom::DueDate.as_token().to_string(),
        );
        let moved = schedule_of(&fields)
            .expect("a whole schedule reads")
            .after(Outcome::Ran, date(2026, 8, 21));
        assert_eq!(
            moved.counts_from,
            date(2026, 8, 8),
            "the 8th is the day the cycle fell due; the 20th is only when it was let back"
        );
    }

    /// **Writing a snooze day moves the stored due moment**, so the owed read
    /// needs no arithmetic of its own: the key is one the loop carrier names.
    #[test]
    fn a_snooze_day_moves_the_stored_due_moment() {
        let before = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let projected = snoozed_until("2026-08-20");
        assert_eq!(
            moved_due_moment(
                &[&Rhythms],
                Some(date(2026, 8, 8)),
                &projected,
                date(2026, 9, 1)
            ),
            DueMove::Set(date(2026, 8, 20)),
        );
        assert!(
            Rhythms
                .interface()
                .fields
                .iter()
                .any(|field| field.key == SNOOZED_UNTIL),
            "a write naming only the snooze day has to reach the mover, which asks the \
             interface: {before:?}"
        );
    }

    /// **A snooze names its day, and the day has to be after the check-in's
    /// own.** Every way of not doing so is its own refusal, and the one good
    /// case rides beside them, or a build that refused every snooze would pass.
    #[test]
    fn a_snooze_must_name_a_day_after_its_own() {
        let on = date(2026, 8, 10);
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, Some("2026-08-20"), on),
            Ok(Some(date(2026, 8, 20)))
        );
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, None, on),
            Err(SnoozeDayRefused::Missing { on })
        );
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, Some("  "), on),
            Err(SnoozeDayRefused::Missing { on }),
            "a blank day is no day"
        );
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, Some("next week"), on),
            Err(SnoozeDayRefused::Unreadable {
                held: "next week".to_string(),
                on
            })
        );
        // **Each refusal names the check-in's own day**, so it can be followed
        // by a caller who does not know what that day was.
        for refused in [
            snooze_day_of(Outcome::Snoozed, None, on),
            snooze_day_of(Outcome::Snoozed, Some("next week"), on),
            snooze_day_of(Outcome::Snoozed, Some("2026-08-01"), on),
        ] {
            let said = refused.expect_err("each is refused").to_string();
            assert!(said.contains("2026-08-10"), "{said}");
        }
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, Some("2026-08-10"), on),
            Err(SnoozeDayRefused::NotAfter {
                day: date(2026, 8, 10),
                on
            }),
            "the day of the check-in itself is not after it"
        );
        assert_eq!(
            snooze_day_of(Outcome::Snoozed, Some("2026-08-01"), on),
            Err(SnoozeDayRefused::NotAfter {
                day: date(2026, 8, 1),
                on
            })
        );
    }

    /// **Only a snooze carries a snooze day.** A ran or skipped check-in that
    /// sends one has said two things about one schedule.
    #[test]
    fn a_consuming_check_in_refuses_a_snooze_day() {
        let on = date(2026, 8, 10);
        for outcome in [Outcome::Ran, Outcome::Skipped] {
            assert_eq!(
                snooze_day_of(outcome, Some("2026-08-20"), on),
                Err(SnoozeDayRefused::NotASnooze),
                "{outcome:?} consumes the cycle"
            );
            assert_eq!(snooze_day_of(outcome, None, on), Ok(None));
        }
    }

    /// **The next ran or skipped check-in ends the snooze, and no write takes
    /// the day off.** The outcome it writes is what ends it, so the loop is back
    /// on its own cadence while the old day stays in the record.
    #[test]
    fn a_ran_or_skipped_check_in_ends_the_snooze() {
        let held = snoozed_until("2026-08-20");
        for outcome in [Outcome::Ran, Outcome::Skipped] {
            let written = check_in(&held, outcome, date(2026, 8, 21))
                .expect("a whole schedule takes a check-in");
            assert!(
                !written.contains_key(SNOOZED_UNTIL),
                "{outcome:?} writes no snooze key, since no write can clear one: {written:?}"
            );
            let mut after = held.clone();
            after.extend(written);
            assert_eq!(
                Rhythms.due(&after),
                Due::On(date(2026, 8, 28)),
                "back on its own cadence, a week from the check-in"
            );
        }

        // **The stored due moment is recomputed by a write naming a key the
        // loop carrier watches**, and `outcome` is not one. A run on the day the
        // cycle already counts from moves nothing, yet it must still reach the
        // mover, or the due moment keeps the snooze day.
        let same_day = check_in(&held, Outcome::Ran, date(2026, 8, 1))
            .expect("a whole schedule takes a check-in");
        assert_eq!(
            same_day.get(COUNTS_FROM).map(String::as_str),
            Some("2026-08-01"),
            "{same_day:?}"
        );
        let never = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let written = check_in(&never, Outcome::Ran, date(2026, 8, 1))
            .expect("a whole schedule takes a check-in");
        assert!(
            !written.contains_key(COUNTS_FROM),
            "a loop that held no snooze day writes nothing it did not move: {written:?}"
        );
        let written = check_in(&held, Outcome::Snoozed, date(2026, 8, 12))
            .expect("a whole schedule takes a check-in");
        assert!(
            !written.contains_key(SNOOZED_UNTIL),
            "a snooze's own day is sent by the caller, not written here: {written:?}"
        );
    }

    /// **A snooze day counts only while the last check-in was the snooze that
    /// named it.** Held beside any other outcome, or none, it holds nothing
    /// back, and a day that is not a date is ignored there rather than loud.
    #[test]
    fn a_snooze_day_counts_only_while_the_last_check_in_was_a_snooze() {
        for day in ["2026-08-20", "after lunch"] {
            for outcome in [Some(Outcome::Ran), Some(Outcome::Skipped), None] {
                let mut fields = snoozed_until(day);
                match outcome {
                    Some(outcome) => {
                        fields.insert(OUTCOME.to_string(), outcome.as_token().to_string());
                    }
                    None => {
                        fields.remove(OUTCOME);
                    }
                }
                assert_eq!(
                    Rhythms.due(&fields),
                    Due::On(date(2026, 8, 8)),
                    "{day:?} beside {outcome:?}"
                );
            }
        }
        assert_eq!(
            Rhythms.due(&snoozed_until("2026-08-20")),
            Due::On(date(2026, 8, 20)),
            "the positive: beside a snooze it holds the loop back"
        );
    }

    /// **Three outcomes, and the difference is whether the cycle is consumed.**
    /// A run and a skip move the schedule identically; only the record they
    /// leave tells them apart. A snooze moves nothing.
    #[test]
    fn a_skip_advances_the_cycle_and_a_snooze_does_not() {
        let fields = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let on = date(2026, 8, 10);

        let ran = check_in(&fields, Outcome::Ran, on).expect("a whole schedule takes a check-in");
        let skipped =
            check_in(&fields, Outcome::Skipped, on).expect("a whole schedule takes a check-in");
        assert_eq!(
            ran.get(COUNTS_FROM),
            skipped.get(COUNTS_FROM),
            "a skipped cycle advances exactly as a completed one does",
        );
        assert_eq!(ran.get(COUNTS_FROM).map(String::as_str), Some("2026-08-10"));
        assert_eq!(
            (
                ran.get(OUTCOME).map(String::as_str),
                skipped.get(OUTCOME).map(String::as_str)
            ),
            (Some("ran"), Some("skipped")),
            "and the record is the only place the difference survives",
        );

        let snoozed =
            check_in(&fields, Outcome::Snoozed, on).expect("a whole schedule takes a check-in");
        assert_eq!(
            snoozed.get(COUNTS_FROM),
            None,
            "a snooze writes no schedule date, so the fold keeps the one it had",
        );
        assert_eq!(
            snoozed.get(LAST_CHECK_IN).map(String::as_str),
            Some("2026-08-10"),
            "…but it is still a check-in, and it says when it happened",
        );
    }

    /// A rhythm that holds a cadence and a policy and has never been checked
    /// in — the shape `add_entity` plus one capture leaves behind.
    fn unopened(advances_from: AdvancesFrom) -> BTreeMap<String, String> {
        let mut fields = weekly(date(2026, 8, 1), advances_from);
        fields.remove(COUNTS_FROM);
        fields
    }

    /// **A loop with no basis yet is opened by the check-in itself**, and the
    /// basis is that check-in's own date.
    ///
    /// **Asserted under BOTH policies, which is the whole point of the case.**
    /// `advances_from` chooses between the day a cycle fell due and the day
    /// the check-in happened, and on an opening check-in no cycle has ever
    /// fallen due — so the policy has nothing to choose between and the two
    /// must agree. A build that ran the opening date through
    /// [`Schedule::after`] would pass under `CheckInDate` and put the basis a
    /// whole cadence late under `DueDate`.
    #[test]
    fn an_opening_check_in_derives_the_basis_from_its_own_date() {
        let on = date(2026, 6, 14);
        for advances_from in AdvancesFrom::ALL {
            let fields = unopened(advances_from);
            let opened = check_in(&fields, Outcome::Ran, on)
                .expect("a cadenced loop with no basis takes the check-in that opens it");
            assert_eq!(
                opened.get(COUNTS_FROM).map(String::as_str),
                Some("2026-06-14"),
                "under {}, the basis is the check-in's own date",
                advances_from.as_token(),
            );

            // **The read the caller actually makes**, folded the way the store
            // folds it: what the loop holds now is what it held plus what this
            // check-in wrote.
            let mut folded = fields.clone();
            folded.extend(opened.clone());
            assert_eq!(
                schedule_of(&folded)
                    .expect("an opened loop reads a whole schedule")
                    .due_on(),
                date(2026, 6, 21),
                "and the next one is a cadence after it, under {}",
                advances_from.as_token(),
            );
        }
    }

    /// **Only an outcome that consumes the cycle opens a loop.**
    ///
    /// A snooze is defined as not moving the schedule, and on a loop with no
    /// basis there is no schedule to leave where it was — so it refuses, and
    /// it refuses naming the key a caller can add. A run and a skip both open
    /// it, and they open it identically, exactly as they advance an opened one
    /// identically.
    #[test]
    fn only_an_outcome_that_consumes_the_cycle_opens_a_loop() {
        let on = date(2026, 6, 14);
        let fields = unopened(AdvancesFrom::CheckInDate);

        let ran = check_in(&fields, Outcome::Ran, on).expect("a run opens it");
        let skipped = check_in(&fields, Outcome::Skipped, on).expect("a skip opens it too");
        assert_eq!(
            ran.get(COUNTS_FROM),
            skipped.get(COUNTS_FROM),
            "a skipped opening cycle rests on the same basis a completed one does",
        );

        let refused = check_in(&fields, Outcome::Snoozed, on)
            .expect_err("a snooze moves nothing, so it cannot open a loop that has no basis");
        assert_eq!(refused.key, COUNTS_FROM);
        assert_eq!(
            refused.held, None,
            "and it is the key nobody wrote rather than a value to correct",
        );
    }

    /// **The derive adds a key nobody wrote; it never overrules one somebody
    /// did.** A basis that is present and unreadable is a value to correct, and
    /// silently replacing it would throw away what the caller meant to say.
    #[test]
    fn an_opening_derive_does_not_rescue_a_basis_that_is_unreadable() {
        let mut fields = unopened(AdvancesFrom::CheckInDate);
        fields.insert(COUNTS_FROM.to_string(), "sometime".to_string());

        let refused = check_in(&fields, Outcome::Ran, date(2026, 6, 14))
            .expect_err("a basis that is there and unreadable is not one to derive over");
        assert_eq!(refused.key, COUNTS_FROM);
        assert_eq!(refused.held.as_deref(), Some("sometime"));
    }

    /// **A loop short of its cadence still refuses, and the derive does not
    /// reach it.** The opening derive supplies the one key a check-in can know
    /// by itself; it cannot invent how long a cycle lasts.
    #[test]
    fn an_opening_check_in_cannot_invent_a_cadence() {
        let mut fields = unopened(AdvancesFrom::CheckInDate);
        fields.remove(CADENCE_DAYS);

        let refused = check_in(&fields, Outcome::Ran, date(2026, 6, 14))
            .expect_err("no check-in can say how long a cycle lasts");
        assert_eq!(refused.key, CADENCE_DAYS);
    }

    /// **A key the rhythm does not hold is named, and a key it holds wrongly is
    /// named differently.** Both are the caller's to repair and the repairs are
    /// not the same, so one sentence for both would send a reader looking for
    /// the wrong thing.
    #[test]
    fn a_rhythm_short_of_a_key_says_which_one_and_takes_no_check_in() {
        let mut fields = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        fields.remove(CADENCE_DAYS);

        let refused = check_in(&fields, Outcome::Ran, date(2026, 8, 10))
            .expect_err("a rhythm that cannot say how often takes no check-in");
        assert_eq!(refused.key, CADENCE_DAYS);
        assert_eq!(refused.held, None);
        // A rhythm short of a cadence is told about both shapes.
        let said = refused.to_string();
        assert!(
            said.contains(CADENCE_DAYS) && said.contains(RRULE),
            "{said}"
        );

        fields.insert(CADENCE_DAYS.to_string(), "7".to_string());
        fields.insert(ADVANCES_FROM.to_string(), "whenever".to_string());
        let refused = check_in(&fields, Outcome::Ran, date(2026, 8, 10))
            .expect_err("a value outside the vocabulary is not a choice");
        assert_eq!(refused.held.as_deref(), Some("whenever"));

        // And an unreadable schedule is loud rather than quiet: it surfaces as
        // overdue instead of vanishing from every answer for ever.
        assert!(Rhythms.due(&fields).owed_on(date(2026, 8, 10)));
    }

    /// **A loop carrying none of a schedule is not late, and one carrying half
    /// of it is.**
    ///
    /// One answer for the two marks every person, place and project overdue: a
    /// check that says "late" whenever it cannot read a schedule says it
    /// loudest about the things that have none.
    ///
    /// **The distinction is what the loop CARRIES, not what it is.** A loop
    /// somebody wrote down and has not put a schedule on is the fern — watered
    /// when it looks dry — and nagging it invents a promise nobody made. A loop
    /// carrying a cadence and no date is the half-built one, and the loud
    /// answer is what gets it finished.
    ///
    /// Both in one case, because either alone passes against a build that
    /// answers the same for everything.
    ///
    /// **`runs_out` and `decide_by` are found by the key they carry, not by
    /// any kind, and a bad value is loud rather than silent** — the same
    /// contract every carrier in this file keeps.
    #[test]
    fn runs_out_and_decide_by_are_found_by_the_key_over_shipped() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();

        let running_out: BTreeMap<String, String> =
            [(RUNS_OUT.to_string(), "2026-09-01".to_string())]
                .into_iter()
                .collect();
        assert_eq!(
            owed(&asked, &running_out),
            Due::On(date(2026, 9, 1)),
            "a thing carrying runs_out was not found among the shipped carriers",
        );

        let deciding: BTreeMap<String, String> =
            [(DECIDE_BY.to_string(), "2026-10-15".to_string())]
                .into_iter()
                .collect();
        assert_eq!(
            owed(&asked, &deciding),
            Due::On(date(2026, 10, 15)),
            "a thing carrying decide_by was not found among the shipped carriers",
        );

        let garbled: BTreeMap<String, String> = [(RUNS_OUT.to_string(), "not a date".to_string())]
            .into_iter()
            .collect();
        assert_eq!(
            owed(&asked, &garbled),
            Due::Unreadable,
            "a runs_out value that will not parse is loud, not silently absent",
        );

        // A thing carrying neither key is nobody's business.
        assert_eq!(
            owed(&asked, &BTreeMap::new()),
            Due::Never,
            "a thing with no schedule of any kind owes nothing",
        );
    }

    /// **A finished work item or project owes nothing, and nothing else does
    /// that.** The same decide-by day is owed on a work item at `now`, owed on a
    /// thing of another kind that carries a `status` of its own, and not owed on a
    /// work item or a project at `done`. The mover agrees: the finished one
    /// loses its stored moment and the one back at `now` gets it again.
    #[test]
    fn a_finished_work_item_or_project_is_not_owed_and_nothing_else_is_finished() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        let held = |status: &str| -> BTreeMap<String, String> {
            [
                (DECIDE_BY.to_string(), "2026-01-01".to_string()),
                ("status".to_string(), status.to_string()),
            ]
            .into_iter()
            .collect()
        };
        let past = date(2026, 6, 1);
        let none = BTreeMap::new();

        for kind in ["work", "project"] {
            assert!(
                owed_as(kind, &asked, &held("now"), &none).owed_on(past),
                "{kind} at now with a past decide_by is owed",
            );
            assert!(
                !owed_as(kind, &asked, &held("done"), &none).owed_on(past),
                "{kind} at done is not owed",
            );
            assert_eq!(
                owed(&asked, &held("done")),
                Due::On(date(2026, 1, 1)),
                "the date stays on the record: only the kind-aware question leaves it out",
            );
        }
        assert!(
            owed_as("thing", &asked, &held("done"), &none).owed_on(past),
            "a status on a thing of another kind finishes nothing",
        );

        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                Some(date(2026, 1, 1)),
                &held("now"),
                &held("done"),
                &none,
                date(2026, 9, 1),
            ),
            DueMove::Cleared,
        );
        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                None,
                &held("now"),
                &held("now"),
                &none,
                date(2026, 9, 1)
            ),
            DueMove::Set(date(2026, 1, 1)),
        );
        assert_eq!(
            moved_due_moment_as(
                "thing",
                &asked,
                Some(date(2026, 1, 1)),
                &held("now"),
                &held("done"),
                &none,
                date(2026, 9, 1),
            ),
            DueMove::Unchanged,
        );
    }

    /// **A status word the operator mapped behaves as its shipped word, and a
    /// word nobody mapped is not finished.** The instance's `status_word/<word>`
    /// keys say what a word means. A word mapped to `done` finishes a work item
    /// or project, a word mapped to anything else is owed like that word, a word
    /// with no mapping is owed, and a shipped word means itself whatever a stored
    /// mapping says. A mapping whose value is no shipped word maps nothing.
    #[test]
    fn a_mapped_status_word_behaves_as_its_shipped_word_and_an_unmapped_one_is_unfinished() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        let fields = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let held = |status: &str| fields(&[(DECIDE_BY, "2026-01-01"), ("status", status)]);
        let past = date(2026, 6, 1);
        let mapping = fields(&[
            ("status_word/considering", "someday"),
            ("status_word/closed", "done"),
            ("status_word/vague", "finished"),
        ]);

        assert!(
            owed_as("work", &asked, &held("considering"), &mapping).owed_on(past),
            "a word mapped to an unfinished word is owed like it",
        );
        assert!(
            !owed_as("work", &asked, &held("closed"), &mapping).owed_on(past),
            "a word mapped to done finishes the work",
        );
        assert!(
            !owed_as("project", &asked, &held("closed"), &mapping).owed_on(past),
            "a project reads the mapping the same way",
        );
        assert!(
            owed_as("work", &asked, &held("wrapped up"), &mapping).owed_on(past),
            "a word nobody mapped is not finished",
        );
        assert!(
            owed_as("work", &asked, &held("vague"), &mapping).owed_on(past),
            "a mapping to a word the software does not ship maps nothing",
        );
        assert!(
            owed_as("thing", &asked, &held("closed"), &mapping).owed_on(past),
            "a status on a thing of another kind finishes nothing, mapped or not",
        );
        let hostile = fields(&[("status_word/done", "someday")]);
        assert!(
            !owed_as("work", &asked, &held("done"), &hostile).owed_on(past),
            "a shipped word means itself whatever a stored mapping says",
        );

        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                Some(date(2026, 1, 1)),
                &held("now"),
                &held("closed"),
                &mapping,
                date(2026, 9, 1),
            ),
            DueMove::Cleared,
            "the mover clears the moment of a work item moved into a word that means done",
        );
        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                None,
                &held("closed"),
                &held("considering"),
                &mapping,
                date(2026, 9, 1),
            ),
            DueMove::Set(date(2026, 1, 1)),
            "and puts it back when the work moves to a word that means something unfinished",
        );
    }

    /// **A leftover stored moment is cleared only when finishing or when a
    /// carrier used to answer.** A work item holding a `due_on` that no key
    /// derives, from a write the old code allowed, keeps it through a status
    /// write that does not finish it. The same write clears it when it finishes
    /// the work, and clears it when the key it came from is taken off in the
    /// same write.
    #[test]
    fn a_leftover_due_moment_is_cleared_only_when_finishing_or_a_carrier_used_to_answer() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        let fields = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let leftover = Some(date(2026, 6, 1));

        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                leftover,
                &fields(&[("status", "now")]),
                &fields(&[("status", "next")]),
                &BTreeMap::new(),
                date(2026, 9, 1),
            ),
            DueMove::Unchanged,
            "no carrier answered before or after, so the date was never jojobot's to clear",
        );
        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                leftover,
                &fields(&[("status", "now")]),
                &fields(&[("status", "done")]),
                &BTreeMap::new(),
                date(2026, 9, 1),
            ),
            DueMove::Cleared,
            "finishing clears it whether or not a carrier answered",
        );
        assert_eq!(
            moved_due_moment_as(
                "work",
                &asked,
                leftover,
                &fields(&[(DECIDE_BY, "2026-06-01"), ("status", "now")]),
                &fields(&[("status", "now")]),
                &BTreeMap::new(),
                date(2026, 9, 1),
            ),
            DueMove::Cleared,
            "a carrier answered before and no longer does, so the stored date is stale",
        );
    }

    /// **The empty case goes through [`owed`], not [`Rhythms::due`] alone.**
    /// Screening out "carries none of the interface" is [`Carrier::interface`]
    /// and [`owed`]'s job now, so [`Rhythms::due`] is only ever asked about a
    /// thing that already answers to it — same as every other caller in this
    /// build reaches it.
    #[test]
    fn a_loop_with_no_schedule_is_not_late_and_half_a_schedule_is() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        assert_eq!(
            owed(&asked, &BTreeMap::new()),
            Due::Never,
            "a loop nobody has scheduled owes nothing",
        );
        let half: BTreeMap<String, String> = [(ADVANCES_FROM.to_string(), "due_date".to_string())]
            .into_iter()
            .collect();
        assert_eq!(
            Rhythms.due(&half),
            Due::Unreadable,
            "a loop carrying part of a schedule cannot say when it is due, and says so",
        );
        assert!(Rhythms.due(&half).owed_on(date(2026, 8, 18)));
    }

    /// **`staleness` orders the way a caller building "which has gone quiet
    /// longest" needs: oldest due date first, and an unreadable schedule
    /// ahead of every dated one because it is loud and unmeasured.**
    ///
    /// Three in one case: a real ordering needs at least two dated points to
    /// prove it is not accidentally already sorted, plus the unreadable one
    /// to prove it does not fall in wherever its own date-shaped slot would
    /// place it.
    #[test]
    fn staleness_orders_oldest_due_first_with_unreadable_ahead_of_every_date() {
        let mut ranked = [
            Due::On(date(2026, 3, 1)),
            Due::Unreadable,
            Due::On(date(2026, 1, 1)),
        ];
        ranked.sort_by_key(|due| due.staleness());
        assert_eq!(
            ranked,
            [
                Due::Unreadable,
                Due::On(date(2026, 1, 1)),
                Due::On(date(2026, 3, 1)),
            ],
            "unreadable did not sort ahead of every dated one, or the dates did not sort oldest \
             first: {ranked:?}",
        );
    }

    /// **The day a schedule became unreadable is stamped once.** A later write
    /// on a thing that is still unreadable leaves the stamp where it is, so the
    /// days overdue it measures keep counting. The pair: a thing that was
    /// readable and becomes unreadable is stamped with the day of that write,
    /// whatever date it held before.
    #[test]
    fn the_stamp_for_an_unreadable_schedule_is_written_once() {
        let asked: [&dyn Carrier; 1] = [&Rhythms];
        let none = BTreeMap::new();
        let half: BTreeMap<String, String> = [(ADVANCES_FROM.to_string(), "due_date".to_string())]
            .into_iter()
            .collect();
        let moved = |existing: Option<Date>, held: &BTreeMap<String, String>, today: Date| {
            moved_due_moment_as("rhythm", &asked, existing, held, &half, &none, today)
        };

        // The write that leaves it unreadable stamps its day.
        assert_eq!(
            moved(None, &BTreeMap::new(), date(2026, 9, 1)),
            DueMove::Set(date(2026, 9, 1)),
        );
        // A readable schedule's own date is replaced by that day too.
        assert_eq!(
            moved(
                Some(date(2026, 8, 8)),
                &weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate),
                date(2026, 9, 1),
            ),
            DueMove::Set(date(2026, 9, 1)),
        );
        // One that was already unreadable and was never stamped gets its stamp.
        assert_eq!(
            moved(None, &half, date(2026, 9, 20)),
            DueMove::Set(date(2026, 9, 20)),
        );
        // Becoming readable replaces the stamp with the real day.
        assert_eq!(
            moved_due_moment_as(
                "rhythm",
                &asked,
                Some(date(2026, 9, 1)),
                &half,
                &weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate),
                &none,
                date(2026, 9, 20),
            ),
            DueMove::Set(date(2026, 8, 8)),
        );
        // A later write, on a later day, finds the stamp and leaves it.
        assert_eq!(
            moved(Some(date(2026, 9, 1)), &half, date(2026, 9, 20)),
            DueMove::Unchanged,
        );
    }

    /// **A loop that is declared but never checked in is not late — that is
    /// what `add_entity` plus nothing else leaves behind, the day it is
    /// created and every day after until somebody checks in.**
    ///
    /// A basis that is PRESENT and unreadable is a different fact and stays
    /// loud: `opens_the_loop` already draws this line for `check_in` (a value
    /// to correct rather than one to overrule), and `due` must draw it the
    /// same way, or a garbled basis quietly stops being late.
    ///
    /// Both in one case, for the reason the pairing above gives: either alone
    /// passes against a build that treats every unreadable schedule the same.
    #[test]
    fn a_declared_loop_with_no_check_in_yet_is_not_late_and_a_garbled_basis_still_is() {
        let declared = unopened(AdvancesFrom::CheckInDate);
        assert_eq!(
            Rhythms.due(&declared),
            Due::NotYetOpened,
            "a cadence and a policy with no basis yet is what creating the loop leaves \
             behind, not a defect",
        );
        assert!(
            !Rhythms.due(&declared).owed_on(date(2026, 8, 1)),
            "…so it is not late on the day it was declared",
        );

        let mut garbled = declared.clone();
        garbled.insert(COUNTS_FROM.to_string(), "sometime".to_string());
        assert_eq!(
            Rhythms.due(&garbled),
            Due::Unreadable,
            "a basis that is there and unreadable stays loud, unlike one that was never written",
        );
        assert!(Rhythms.due(&garbled).owed_on(date(2026, 8, 1)));
    }

    /// **Something carrying none of any carrier's keys owes nothing**, which
    /// is what this whole shape is for: a person carries none of a loop's
    /// schedule, and a check that reads "cannot compute" as "late" marks
    /// every one of them.
    #[test]
    fn something_carrying_no_carriers_keys_owes_nothing() {
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        assert_eq!(
            owed(&asked, &BTreeMap::new()),
            Due::Never,
            "nobody computes a due moment over an empty set of fields",
        );
        // The positive in the same read: the carrier that IS there answers.
        let whole = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        assert!(
            matches!(owed(&asked, &whole), Due::On(_)),
            "and the loop carrier does compute one",
        );
    }

    /// **A promise falls due the day it names, and stops owing the moment it
    /// ends** — whichever way it ended. Each negative is paired with the
    /// positive it depends on: a build that never read the day would pass the
    /// ended halves, and one that ignored `ended` would pass the dated half.
    #[test]
    fn a_promise_is_owed_on_its_day_until_it_ends() {
        let carriers: Vec<&dyn Carrier> = vec![&Promises];
        let mut open = BTreeMap::new();
        open.insert(PROMISED_BY.to_string(), "2026-07-01".to_string());
        assert_eq!(owed(&carriers, &open), Due::On(date(2026, 7, 1)));

        for end in PromiseEnd::ALL {
            let mut ended = open.clone();
            ended.insert(ENDED.to_string(), end.as_token().to_string());
            assert_eq!(
                owed(&carriers, &ended),
                Due::Never,
                "a promise that ended {} still owes",
                end.as_token()
            );
        }
        // A day that will not read is loud, as every carrier's is.
        let mut garbled = BTreeMap::new();
        garbled.insert(PROMISED_BY.to_string(), "soon".to_string());
        assert_eq!(owed(&carriers, &garbled), Due::Unreadable);
        // A thing with none of its keys owes nothing.
        assert_eq!(owed(&carriers, &BTreeMap::new()), Due::Never);
    }

    /// **A carrier is found by the keys a thing carries, never by its kind.**
    ///
    /// `Pledges` here claims no kind at all — there is nothing left on
    /// [`Carrier`] to claim one with — and it is still found, purely because
    /// the fields it is handed carry its interface's key. This is the case
    /// that proves the point of routing through the structural matcher: a
    /// carrier registered for one kind's business, asked about a thing of a
    /// kind nobody wrote a line of code to name, still answers.
    ///
    /// Paired with the same negative as above, under this carrier instead of
    /// the shipped one: carrying none of its key still owes nothing.
    #[test]
    fn a_carrier_the_read_never_named_a_kind_for_is_still_found_by_its_keys() {
        struct Pledges;
        impl Carrier for Pledges {
            fn interface(&self) -> types::DeclaredType {
                types::DeclaredType::new(
                    "promises",
                    vec![types::Field::new("promised_for", types::ValueType::Date)],
                )
            }
            fn due(&self, fields: &BTreeMap<String, String>) -> Due {
                match fields.get("promised_for").map(|held| held.trim().parse()) {
                    Some(Ok(day)) => Due::On(day),
                    Some(Err(_)) => Due::Unreadable,
                    None => Due::Never,
                }
            }
        }

        let pledges = Pledges;
        let carriers: Vec<&dyn Carrier> = vec![&pledges];

        let mut promised = BTreeMap::new();
        promised.insert("promised_for".to_string(), "2026-08-01".to_string());
        assert_eq!(
            owed(&carriers, &promised),
            Due::On(date(2026, 8, 1)),
            "found by the key it carries, with no kind named anywhere in this call",
        );
        assert_eq!(
            owed(&carriers, &BTreeMap::new()),
            Due::Never,
            "…and carrying none of it still owes nothing",
        );
    }

    /// **When two carriers answer for one thing, every question about it is put
    /// to the same one.** The due day, the reason it cannot be said, whether it is
    /// derived and whether the thing has ended each read off the carrier that
    /// answers for the fields. The carriers differ on all four, so a question put
    /// to another carrier than the rest changes its answer. Asked in the other
    /// order, the other carrier answers all four, which is the positive the first
    /// order's answers rest on.
    #[test]
    fn every_question_about_a_thing_is_put_to_the_one_carrier_that_answers_for_it() {
        struct Pledges {
            day: Date,
            derives: bool,
            ends: bool,
            lacks: Option<&'static str>,
        }
        impl Carrier for Pledges {
            fn interface(&self) -> types::DeclaredType {
                types::DeclaredType::new(
                    "pledges",
                    vec![types::Field::new("promised_for", types::ValueType::Date)],
                )
            }
            fn due(&self, _: &BTreeMap<String, String>) -> Due {
                Due::On(self.day)
            }
            fn derives_due(&self) -> bool {
                self.derives
            }
            fn ending(&self) -> Option<Ending> {
                self.ends.then(open_ending)
            }
            fn unreadable_because(&self, _: &BTreeMap<String, String>) -> Option<Unreadable> {
                self.lacks.map(|key| Unreadable {
                    lacks: vec![key],
                    will_not_parse: Vec::new(),
                })
            }
        }

        let ending = Pledges {
            day: date(2026, 8, 1),
            derives: true,
            ends: true,
            lacks: Some("schedule"),
        };
        let lasting = Pledges {
            day: date(2026, 9, 1),
            derives: false,
            ends: false,
            lacks: None,
        };
        let held: BTreeMap<String, String> = [
            ("promised_for".to_string(), "2026-08-01".to_string()),
            (ENDED.to_string(), "kept".to_string()),
        ]
        .into_iter()
        .collect();
        let none = BTreeMap::new();
        let answers = |asked: &[&dyn Carrier]| {
            (
                owed(asked, &held),
                unreadable_because(asked, &held),
                due_is_derived(asked, &held),
                owes_as("thing", asked, &held, &none),
            )
        };

        assert_eq!(
            answers(&[&ending, &lasting]),
            (
                Due::On(date(2026, 8, 1)),
                Some(Unreadable {
                    lacks: vec!["schedule"],
                    will_not_parse: Vec::new(),
                }),
                true,
                Owes::Finished,
            ),
            "the carrier asked first answers all four",
        );
        assert_eq!(
            answers(&[&lasting, &ending]),
            (
                Due::On(date(2026, 9, 1)),
                None,
                false,
                Owes::Due(Due::On(date(2026, 9, 1))),
            ),
            "asked in the other order, the other carrier answers all four",
        );
    }

    /// **The case that matters most: an input changes with no check-in, and
    /// the stored due moment moves with it.**
    ///
    /// A cadence edited directly — a plain field write, nothing that runs
    /// through [`check_in`] — is the failure mode this whole slice exists
    /// for: a stored moment nobody updates nags at the wrong time forever.
    ///
    /// Paired: the SAME projected fields, unchanged from what is already
    /// stored, move nothing — or every write would carry a due moment
    /// whether or not it had one to report. And a not-yet-opened loop
    /// (shipped two slices ago) is asked the same question and still answers
    /// `Unchanged`, never a bogus date — the state this fix must not quietly
    /// paper over.
    #[test]
    fn a_cadence_changed_with_no_check_in_moves_the_stored_due_moment() {
        let existing = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let existing_due_on = match Rhythms.due(&existing) {
            Due::On(day) => Some(day),
            other => panic!("the fixture is expected to already be due somewhere: {other:?}"),
        };

        // The cadence alone changes, from a plain capture — nothing here is
        // a check-in.
        let mut changed_cadence = existing.clone();
        changed_cadence.insert(CADENCE_DAYS.to_string(), "14".to_string());
        assert_eq!(
            moved_due_moment(
                &[&Rhythms],
                existing_due_on,
                &changed_cadence,
                date(2026, 9, 1)
            ),
            DueMove::Set(date(2026, 8, 15)),
            "the cadence moved, so the due moment moves with it, with no check-in in sight",
        );

        // The paired negative: the same fields, unmoved, move nothing.
        assert_eq!(
            moved_due_moment(&[&Rhythms], existing_due_on, &existing, date(2026, 9, 1)),
            DueMove::Unchanged,
            "unchanged fields carry no new due moment to store",
        );

        // The not-yet-opened state survives this: never a bogus date.
        let declared = unopened(AdvancesFrom::CheckInDate);
        assert_eq!(
            moved_due_moment(&[&Rhythms], None, &declared, date(2026, 9, 1)),
            DueMove::Unchanged,
            "a declared, never-checked-in loop is not due, and this must not invent a date for it",
        );
    }

    /// **Clearing `cadence_days` alone leaves the other two keys behind, and
    /// they read [`Due::Unreadable`] rather than quiet.** The advisory names
    /// exactly those two, in the fixed order a reader expects.
    #[test]
    fn clearing_cadence_days_alone_names_the_two_keys_left_behind() {
        let mut current = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        current.remove(CADENCE_DAYS);
        let remaining = half_cleared_schedule(&[CADENCE_DAYS.to_string()], &current)
            .expect("clearing cadence_days leaves two keys behind — that is exactly the case");
        assert_eq!(remaining, vec![ADVANCES_FROM, COUNTS_FROM]);
        assert_eq!(
            Rhythms.due(&current),
            Due::Unreadable,
            "the fixture must actually read unreadable, or this case tests nothing: {current:?}",
        );
    }

    /// **A calendar loop a check-in has anchored carries `anchored_on` and may
    /// carry `snoozed_until`, and both are named when the rest is cleared.**
    /// Clearing the rule, the policy and the basis from such a loop leaves it
    /// reading [`Due::Unreadable`], so the advisory names what is left.
    #[test]
    fn clearing_a_checked_in_rule_loop_names_anchored_on_and_snoozed_until() {
        let mut current: BTreeMap<String, String> = BTreeMap::new();
        current.insert(ANCHORED_ON.to_string(), "2026-08-01".to_string());
        assert_eq!(Rhythms.due(&current), Due::Unreadable, "{current:?}");
        let cleared = [RRULE, ADVANCES_FROM, COUNTS_FROM].map(str::to_string);
        assert_eq!(
            half_cleared_schedule(&cleared, &current),
            Some(vec![ANCHORED_ON]),
            "the anchor still holds the loop overdue"
        );
        current.insert(SNOOZED_UNTIL.to_string(), "2026-08-09".to_string());
        assert_eq!(
            half_cleared_schedule(&cleared, &current),
            Some(vec![ANCHORED_ON, SNOOZED_UNTIL]),
            "a snooze day is part of what is left, in the order the schedule keys read"
        );
    }

    /// **Clearing `advances_from` alone leaves a schedule that still reads**: the
    /// policy falls back to the cadence's default, so nothing is left shouting.
    #[test]
    fn clearing_advances_from_alone_leaves_a_schedule_that_reads() {
        let mut current = weekly(date(2026, 8, 1), AdvancesFrom::DueDate);
        current.remove(ADVANCES_FROM);
        assert_eq!(
            half_cleared_schedule(&[ADVANCES_FROM.to_string()], &current),
            None
        );
        assert_ne!(Rhythms.due(&current), Due::Unreadable, "{current:?}");
        assert_eq!(
            schedule_of(&current).expect("reads").advances_from,
            AdvancesFrom::CheckInDate,
            "a number of days counts from the day it was done"
        );
    }

    /// **A cadence with no `advances_from` is a whole schedule**: the policy
    /// defaults beside the cadence, a calendar rule from the day it fell due and
    /// a number of days from the day it was done, and a named policy wins.
    #[test]
    fn a_cadence_without_advances_from_defaults_its_policy_and_a_named_one_wins() {
        let mut days: BTreeMap<String, String> = BTreeMap::new();
        days.insert(CADENCE_DAYS.to_string(), "30".to_string());
        days.insert(COUNTS_FROM.to_string(), "2026-08-01".to_string());
        assert_eq!(
            schedule_of(&days).expect("reads").advances_from,
            AdvancesFrom::CheckInDate
        );
        assert_eq!(
            defaulted_advances_from(&days),
            Some(AdvancesFrom::CheckInDate)
        );

        let mut rule: BTreeMap<String, String> = BTreeMap::new();
        rule.insert(RRULE.to_string(), "FREQ=MONTHLY;BYMONTHDAY=1".to_string());
        rule.insert(COUNTS_FROM.to_string(), "2026-01-01".to_string());
        assert_eq!(
            schedule_of(&rule).expect("reads").advances_from,
            AdvancesFrom::DueDate
        );
        assert_eq!(defaulted_advances_from(&rule), Some(AdvancesFrom::DueDate));

        rule.insert(ADVANCES_FROM.to_string(), "check_in_date".to_string());
        assert_eq!(
            schedule_of(&rule).expect("reads").advances_from,
            AdvancesFrom::CheckInDate,
            "a policy the rhythm names wins over the default"
        );
        assert_eq!(defaulted_advances_from(&rule), None);
    }

    /// **One function answers the default policy, and both callers read it.**
    /// The schedule a rhythm reads and the receipt that names the applied
    /// default agree for a number of days and for a calendar rule.
    #[test]
    fn the_default_policy_is_one_answer_for_the_schedule_and_the_receipt() {
        let mut days: BTreeMap<String, String> = BTreeMap::new();
        days.insert(CADENCE_DAYS.to_string(), "30".to_string());
        days.insert(COUNTS_FROM.to_string(), "2026-08-01".to_string());
        let mut rule: BTreeMap<String, String> = BTreeMap::new();
        rule.insert(RRULE.to_string(), "FREQ=MONTHLY;BYMONTHDAY=1".to_string());
        rule.insert(COUNTS_FROM.to_string(), "2026-08-01".to_string());
        for (fields, is_rule) in [(&days, false), (&rule, true)] {
            let one_answer = AdvancesFrom::default_for(is_rule);
            assert_eq!(
                schedule_of(fields).expect("reads").advances_from,
                one_answer
            );
            assert_eq!(defaulted_advances_from(fields), Some(one_answer));
        }
        assert_ne!(
            AdvancesFrom::default_for(true),
            AdvancesFrom::default_for(false),
            "the two cadences default to different policies, or the function decides nothing"
        );
    }

    /// **A rhythm repeats one way**: a write that leaves both a number of days
    /// and a calendar rule is the one refused, and a write touching neither key
    /// is not asked.
    #[test]
    fn a_write_that_leaves_two_cadences_is_the_one_refused() {
        let nothing = BTreeMap::new();
        let mut days = BTreeMap::new();
        days.insert(CADENCE_DAYS.to_string(), "30".to_string());
        let mut both = days.clone();
        both.insert(RRULE.to_string(), "FREQ=DAILY".to_string());
        assert!(leaves_two_cadences(&days, &both));
        assert!(leaves_two_cadences(&nothing, &both));
        assert!(!leaves_two_cadences(&nothing, &days));
        // A loop that already holds both stays repairable by a write that touches neither.
        let mut noted = both.clone();
        noted.insert("note".to_string(), "looked".to_string());
        assert!(!leaves_two_cadences(&both, &noted));
    }

    /// **A rule is judged when it is set, not on every write after.**
    #[test]
    fn a_rule_is_refused_when_it_is_set_and_only_then() {
        let nothing = BTreeMap::new();
        let with = |rule: &str| -> BTreeMap<String, String> {
            [(RRULE.to_string(), rule.to_string())]
                .into_iter()
                .collect()
        };
        assert!(refuses_a_rule(&nothing, &with("FREQ=MONTHLY;BYMONTHDAY=1")).is_none());
        assert!(refuses_a_rule(&nothing, &with("FREQ=HOURLY")).is_some());
        assert!(refuses_a_rule(&nothing, &with("often")).is_some());
        let held = with("FREQ=HOURLY");
        assert!(refuses_a_rule(&held, &held).is_none());
    }

    /// **The mirror half: `advances_from` with no cadence is the write
    /// refused, a whole schedule and no schedule are not.** Each negative sits
    /// beside the positive it depends on.
    #[test]
    fn a_write_that_leaves_advances_from_without_a_cadence_is_the_one_refused() {
        let nothing = BTreeMap::new();
        let mut advances_only = BTreeMap::new();
        advances_only.insert(ADVANCES_FROM.to_string(), "due_date".to_string());
        let mut whole = advances_only.clone();
        whole.insert(CADENCE_DAYS.to_string(), "30".to_string());

        assert!(leaves_advances_from_without_a_cadence(
            &nothing,
            &advances_only
        ));
        assert!(!leaves_advances_from_without_a_cadence(&nothing, &whole));
        assert!(!leaves_advances_from_without_a_cadence(&nothing, &nothing));
        // Taking the cadence off a whole schedule leaves the other key alone.
        assert!(leaves_advances_from_without_a_cadence(
            &whole,
            &advances_only
        ));
        // Taking both off is switching the schedule off.
        assert!(!leaves_advances_from_without_a_cadence(&whole, &nothing));
        // A loop already holding half a schedule is not asked about a write
        // that touches neither key.
        let mut noted = advances_only.clone();
        noted.insert("note".to_string(), "looked fine".to_string());
        assert!(!leaves_advances_from_without_a_cadence(
            &advances_only,
            &noted
        ));
    }

    /// **`counts_from` is not a trigger key.** Clearing it alone already
    /// reads [`Due::NotYetOpened`] — the correct, quiet shape a declared,
    /// not-yet-opened loop takes — and an advisory here would be noise about
    /// a state that is already right.
    #[test]
    fn clearing_counts_from_alone_is_the_correct_quiet_shape_and_gets_no_advisory() {
        let mut current = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        current.remove(COUNTS_FROM);
        assert_eq!(
            half_cleared_schedule(&[COUNTS_FROM.to_string()], &current),
            None,
            "clearing counts_from alone reaches NotYetOpened, which is already right",
        );
        assert_eq!(Rhythms.due(&current), Due::NotYetOpened);
    }

    /// **Clearing every schedule key together already finishes the job.**
    /// Nothing remains, the loop reads [`Due::Never`], and there is nothing
    /// left to warn about.
    #[test]
    fn clearing_the_whole_schedule_together_needs_no_advisory() {
        let current = BTreeMap::new();
        let cleared = vec![
            CADENCE_DAYS.to_string(),
            ADVANCES_FROM.to_string(),
            COUNTS_FROM.to_string(),
        ];
        assert_eq!(
            half_cleared_schedule(&cleared, &current),
            None,
            "the finishing act is already done, so there is nothing left to name",
        );
        // `Rhythms::due` alone is never reached over none of the schedule —
        // `owed` is what screens that, exactly as the module's other
        // empty-fields cases go through it rather than the carrier directly.
        let carriers: Vec<Box<dyn Carrier>> = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        assert_eq!(owed(&asked, &current), Due::Never);
    }

    /// **A write that clears something other than a schedule key is not this
    /// case at all**, whatever else the thing still carries.
    #[test]
    fn clearing_an_unrelated_key_never_triggers_the_advisory() {
        let current = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        assert_eq!(
            half_cleared_schedule(&["outcome".to_string()], &current),
            None,
            "outcome is not a schedule key, so clearing it says nothing about the schedule",
        );
    }

    /// **The other half: a write that makes the schedule unreadable REMOVES
    /// a due moment left over from before, rather than leaving it stale.**
    ///
    /// Paired with the case above: that one proves a MOVED cadence moves the
    /// stored value; this proves a schedule that stops being computable
    /// takes it off instead — two different outcomes the same mechanism must
    /// tell apart, so a build that only ever does one of them fails the
    /// other.
    #[test]
    fn a_schedule_that_stops_being_computable_clears_the_stored_due_moment() {
        let existing = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        let existing_due_on = match Rhythms.due(&existing) {
            Due::On(day) => Some(day),
            other => panic!("the fixture is expected to already be due somewhere: {other:?}"),
        };

        // counts_from is gone — the half-opened shape, not an absent
        // schedule — so the carrier's answer is `NotYetOpened` now.
        let mut counts_from_cleared = existing.clone();
        counts_from_cleared.remove(COUNTS_FROM);
        assert_eq!(
            moved_due_moment(
                &[&Rhythms],
                existing_due_on,
                &counts_from_cleared,
                date(2026, 9, 1)
            ),
            DueMove::Cleared,
            "the schedule can no longer say when it is due, and a value from before it changed \
             must not survive as if it still could",
        );

        // Paired negative: nothing was ever stored, so there is nothing to
        // take off.
        assert_eq!(
            moved_due_moment(&[&Rhythms], None, &counts_from_cleared, date(2026, 9, 1)),
            DueMove::Unchanged,
            "clearing a due moment that was never there is not a move",
        );
    }

    /// **A schedule that cannot be read stores the day of the write.** The owed
    /// read selects on the stored day alone, so a thing that is late and cannot
    /// say when needs a day to be found by: the day it became unreadable. A day
    /// already stored for that same day moves nothing, a real day from before the
    /// schedule broke is replaced, and a thing with no schedule at all still
    /// stores nothing.
    #[test]
    fn a_schedule_that_cannot_be_read_stores_the_day_of_the_write() {
        let today = date(2026, 9, 1);
        let mut broken = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        broken.insert(CADENCE_DAYS.to_string(), "often".to_string());

        assert_eq!(
            moved_due_moment(&[&Rhythms], None, &broken, today),
            DueMove::Set(today),
            "late from the day it became unreadable",
        );
        assert_eq!(
            moved_due_moment(&[&Rhythms], Some(today), &broken, today),
            DueMove::Unchanged,
            "stamped for this day already",
        );
        assert_eq!(
            moved_due_moment(&[&Rhythms], Some(date(2026, 8, 8)), &broken, today),
            DueMove::Set(today),
            "the day from before the schedule broke is no longer true",
        );
        let none: BTreeMap<String, String> = BTreeMap::new();
        assert_eq!(
            moved_due_moment(&[&Rhythms], None, &none, today),
            DueMove::Unchanged,
            "a thing with no schedule at all is not late",
        );
        let readable = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        assert_eq!(
            moved_due_moment(&[&Rhythms], Some(today), &readable, today),
            DueMove::Set(date(2026, 8, 8)),
            "becoming readable overwrites the stamp with the real day",
        );
    }

    /// **A loop says which keys it lacks and which it cannot parse**, all of them
    /// and not only the first, and says nothing when it can be read.
    #[test]
    fn a_loop_that_cannot_be_read_names_the_keys_in_the_way() {
        let mut broken = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        broken.insert(CADENCE_DAYS.to_string(), "often".to_string());
        broken.remove(ADVANCES_FROM);
        assert_eq!(
            Rhythms.unreadable_because(&broken),
            Some(Unreadable {
                lacks: vec![],
                will_not_parse: vec![CADENCE_DAYS],
            }),
        );
        let readable = weekly(date(2026, 8, 1), AdvancesFrom::CheckInDate);
        assert_eq!(Rhythms.unreadable_because(&readable), None);
        assert_eq!(
            unreadable_because(&[&Rhythms], &broken).map(|why| why.will_not_parse),
            Some(vec![CADENCE_DAYS]),
            "asked through the carrier that answers for the fields",
        );
        assert_eq!(RunsOut.unreadable_because(&broken), None);
    }

    /// **A thing that runs out, or needs a decision, stops being owed when it
    /// carries any ending word, and keeps its day.**
    ///
    /// Paired in one read: the same fields without the word are owed on the day
    /// they name, an empty word ends nothing, and a promise still takes only
    /// its three words. A carrier that ignored the word would pass the first
    /// half alone.
    #[test]
    fn a_thing_that_ended_owes_nothing_and_keeps_its_day() {
        let held = |key: &str, ended: Option<&str>| {
            let mut fields = BTreeMap::from([(key.to_string(), "2026-03-08".to_string())]);
            if let Some(word) = ended {
                fields.insert(ENDED.to_string(), word.to_string());
            }
            fields
        };
        let carriers: [(&dyn Carrier, &str); 2] = [(&RunsOut, RUNS_OUT), (&DecideBy, DECIDE_BY)];
        for (carrier, key) in carriers {
            assert_eq!(
                carrier.due(&held(key, None)),
                Due::On(date(2026, 3, 8)),
                "{key} is owed until it ends"
            );
            assert_eq!(carrier.due(&held(key, Some("kept"))), Due::Never, "{key}");
            assert_eq!(
                carrier.due(&held(key, Some("  "))),
                Due::On(date(2026, 3, 8)),
                "a blank word ends nothing"
            );
            assert_eq!(carrier.also_reads(), [ENDED]);
            let ending = carrier
                .ending()
                .expect("a date that can end names its word");
            assert_eq!(ending.key, ENDED);
            assert!(ending.any_word, "any word ends it, so clearing stays a way");
        }
        assert!(
            !Promises.ending().expect("a promise ends").any_word,
            "a promise's day is required, so its words are a closed list"
        );

        let mut recurring = weekly(date(2026, 3, 1), AdvancesFrom::CheckInDate);
        recurring.insert(ENDED.to_string(), "kept".to_string());
        let carriers = shipped();
        let asked: Vec<&dyn Carrier> = carriers.iter().map(AsRef::as_ref).collect();
        let due = owed_as("rhythm", &asked, &recurring, &BTreeMap::new());
        assert_eq!(
            due,
            Due::On(date(2026, 3, 8)),
            "an ending word does not finish a recurring schedule"
        );
        assert!(due.owed_on(date(2026, 3, 9)));
    }

    /// **A rule is checked against the day the loop will run it from.** The same
    /// rule recurs from an even year, where every other 29 February falls in a
    /// leap year, and never from an odd one. `anchored_on` is the day once a
    /// check-in has set it, else the basis; a loop with no readable day is asked
    /// the fixed question.
    #[test]
    fn a_rule_is_refused_when_it_cannot_recur_from_the_day_the_loop_runs_it_from() {
        use crate::recurrence::RuleRefused;
        let rule = "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29";
        let held = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        let none = BTreeMap::new();
        // From the basis: an odd year is refused naming it, an even year lands.
        assert_eq!(
            refuses_a_rule(&none, &held(&[(RRULE, rule), (COUNTS_FROM, "2027-03-01")])),
            Some(RuleRefused::NeverOccurs {
                from: Some(date(2027, 3, 1))
            })
        );
        assert_eq!(
            refuses_a_rule(&none, &held(&[(RRULE, rule), (COUNTS_FROM, "2028-03-01")])),
            None
        );
        // Once anchored, the anchor decides and the basis does not.
        assert_eq!(
            refuses_a_rule(
                &none,
                &held(&[
                    (RRULE, rule),
                    (COUNTS_FROM, "2027-03-01"),
                    (ANCHORED_ON, "2028-03-01")
                ])
            ),
            None
        );
        assert_eq!(
            refuses_a_rule(
                &none,
                &held(&[
                    (RRULE, rule),
                    (COUNTS_FROM, "2028-03-01"),
                    (ANCHORED_ON, "2027-03-01")
                ])
            ),
            Some(RuleRefused::NeverOccurs {
                from: Some(date(2027, 3, 1))
            })
        );
        // No day yet, or a day that does not read: the fixed question, which this
        // rule passes and a rule no day satisfies does not.
        assert_eq!(refuses_a_rule(&none, &held(&[(RRULE, rule)])), None);
        assert_eq!(
            refuses_a_rule(&none, &held(&[(RRULE, rule), (COUNTS_FROM, "soon")])),
            None
        );
        assert_eq!(
            refuses_a_rule(
                &none,
                &held(&[
                    (RRULE, "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30"),
                    (COUNTS_FROM, "soon")
                ])
            ),
            Some(RuleRefused::NeverOccurs { from: None })
        );
    }

    /// **A write that moves the day a rule runs from is asked the same question
    /// with the rule unchanged**, and a write that moves neither is not asked,
    /// so a stored pair that predates the check stays repairable.
    #[test]
    fn moving_the_day_a_rule_runs_from_is_asked_with_the_rule_unchanged() {
        use crate::recurrence::RuleRefused;
        let rule = "FREQ=YEARLY;INTERVAL=2;BYMONTH=2;BYMONTHDAY=29";
        let held = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        let even = held(&[(RRULE, rule), (COUNTS_FROM, "2028-03-01")]);
        // The basis moves to an odd year: refused. To an even year: lands.
        assert_eq!(
            refuses_a_rule(&even, &held(&[(RRULE, rule), (COUNTS_FROM, "2029-03-01")])),
            Some(RuleRefused::NeverOccurs {
                from: Some(date(2029, 3, 1))
            })
        );
        assert_eq!(
            refuses_a_rule(&even, &held(&[(RRULE, rule), (COUNTS_FROM, "2030-03-01")])),
            None
        );
        // The anchor moves, and decides over the basis.
        assert_eq!(
            refuses_a_rule(
                &even,
                &held(&[
                    (RRULE, rule),
                    (COUNTS_FROM, "2028-03-01"),
                    (ANCHORED_ON, "2029-03-01")
                ])
            ),
            Some(RuleRefused::NeverOccurs {
                from: Some(date(2029, 3, 1))
            })
        );
        // Once anchored, the basis is not the day the rule runs from, so moving
        // it alone asks nothing.
        let anchored = held(&[
            (RRULE, rule),
            (COUNTS_FROM, "2028-03-01"),
            (ANCHORED_ON, "2028-03-01"),
        ]);
        assert_eq!(
            refuses_a_rule(
                &anchored,
                &held(&[
                    (RRULE, rule),
                    (COUNTS_FROM, "2029-03-01"),
                    (ANCHORED_ON, "2028-03-01")
                ])
            ),
            None
        );
        // A stored pair that never recurs, and a write that touches neither:
        // not asked.
        let stored = held(&[(RRULE, rule), (COUNTS_FROM, "2027-03-01")]);
        assert_eq!(refuses_a_rule(&stored, &stored), None);
    }
    #[test]
    fn a_fortnightly_thursday_keeps_its_phase_across_late_check_ins() {
        let mut held = BTreeMap::from([
            (RRULE.into(), "FREQ=WEEKLY;INTERVAL=2;BYDAY=TH".into()),
            (ADVANCES_FROM.into(), "check_in_date".into()),
        ]);
        for (day, outcome, due) in [
            (date(2026, 1, 1), Outcome::Ran, date(2026, 1, 15)),
            (date(2026, 1, 22), Outcome::Ran, date(2026, 1, 29)),
            (date(2026, 2, 3), Outcome::Skipped, date(2026, 2, 12)),
        ] {
            held.extend(check_in(&held, outcome, day).expect("check in"));
            assert_eq!(schedule_of(&held).unwrap().due_on(), due);
            assert_eq!(held[ANCHORED_ON], "2026-01-01");
        }
    }
}
