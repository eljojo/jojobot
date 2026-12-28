//! **What each bot's runs add up to, week by week** — the `usage` records.
//!
//! A usage record is computed from run history at the read and is stored nowhere,
//! so it cannot go stale and no write can reach it. One record answers one bot
//! for one ISO week. This module holds the arithmetic and the shape of the
//! record; the reading of runs and the question of who may see a record belong
//! to the callers.
//!
//! **The week of an event comes from the event's own stored date**, never from a
//! clock the reader holds: a run counts in the week of the day it began, and a
//! compaction in the week of the day its history row was written. The reader's
//! day decides only whether the newest week is still open.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::{Date, ISOWeekDate, Weekday};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::log::ObjectId;
use crate::log::sessions::State;
use crate::memory::search::DocScan;
use crate::memory::{Entity, EntityId, EntityKind};

/// The week, as `YYYY-Www` in ISO 8601 terms.
pub const WEEK: &str = "week";
/// The Monday the week starts on.
pub const FROM: &str = "from";
/// The Sunday the week ends on.
pub const TO: &str = "to";
/// How many runs began in the week.
pub const RUNS: &str = "runs";
/// How many compactions the bot's runs reported in the week.
pub const COMPACTIONS: &str = "compactions";
/// The sum of the totals those compactions set back.
pub const SERVED_AT_COMPACTION: &str = "served_at_compaction";
/// **Everything the bot was served in the week**, the sum of the days in it, each
/// counted on the day the answer was served.
pub const SERVED_CHARS: &str = "served_chars";
/// What `served_chars` is counted by. The only value is [`DAY`].
pub const SERVED_BASIS: &str = "served_basis";
/// The value of [`SERVED_BASIS`] that says every answer is counted on the day it
/// was served, so the week is exact from [`SERVED_COUNTED_FROM`] on.
pub const DAY: &str = "day";
/// The first day any answer was counted on, for the bot. A day before it holds no
/// count, so a week that ended before it reads none however much was served. A bot
/// never served has no such day, and no key.
pub const SERVED_COUNTED_FROM: &str = "served_counted_from";
/// The first day any call of the bot was counted. A day before it holds no count
/// of calls, so a week that ended before it reads none however many calls the bot
/// made. A bot with no counted call has no such day, and no key.
pub const CALLS_COUNTED_FROM: &str = "calls_counted_from";
/// Everything the runs that began in the week were served over their whole lives,
/// counted in the week each run began. It is the only reading of a week before
/// [`SERVED_COUNTED_FROM`], and it is not exact for any other.
pub const SERVED_BY_RUN_START: &str = "served_by_run_start";
/// The prefix of the key that holds one day's served, as `served_<YYYY-MM-DD>`.
/// A day on which nothing was served has no key.
pub const SERVED_ON: &str = "served_";
/// The earliest day the store dated any change of the bot's runs. A compaction
/// before it left no dated record, so a week before it can read low.
pub const COUNTED_FROM: &str = "counted_from";
/// `true` while the reader's day has not passed the week's last day.
pub const PARTIAL: &str = "partial";

/// How many calls the bot made in the week, refused or not. One key per verb
/// follows, as `calls_<verb>`.
pub const CALLS: &str = "calls";
/// How many of those calls were refused. One key per verb follows, as
/// `refused_<verb>`, and one per word that says who fixes the refusal, as
/// `refused_<verb>_<word>`.
pub const REFUSED: &str = "refused";

/// **How a call ended.** A call that reached a verb either landed, or was
/// refused, and a refusal may name who fixes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum CallOutcome {
    /// The verb answered.
    Landed,
    /// The verb, or the gate in front of it, refused. `fix_by` is the word the
    /// refusal carried, and `None` when it carried none.
    Refused {
        /// `retry`, `change` or `person`.
        fix_by: Option<String>,
        /// A closed refusal reason; absent on counts written before codes existed.
        code: Option<String>,
    },
}

impl CallOutcome {
    /// The outcome, who fixes it, and the reason code; absent values use empty tokens.
    pub fn tokens(&self) -> (&'static str, &str, &str) {
        match self {
            CallOutcome::Landed => ("landed", "", ""),
            CallOutcome::Refused { fix_by, code } => (
                "refused",
                fix_by.as_deref().unwrap_or(""),
                code.as_deref().unwrap_or(""),
            ),
        }
    }

    /// The outcome a store's tokens name, or `None` for a combination no call
    /// makes.
    pub fn from_tokens(outcome: &str, fix_by: &str, code: &str) -> Option<Self> {
        match (outcome, fix_by, code) {
            ("landed", "", "") => Some(CallOutcome::Landed),
            ("refused", word, code) => Some(CallOutcome::Refused {
                fix_by: (!word.is_empty()).then(|| word.to_string()),
                code: (!code.is_empty()).then(|| code.to_string()),
            }),
            _ => None,
        }
    }
}

/// A call queued for accounting, before its day is prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub bot: Option<EntityId>,
    pub verb: String,
    pub outcome: CallOutcome,
    pub run: Option<String>,
}

/// The run's known day, or the moment answered in the instance's frame by the lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountDay {
    Known(Date),
    Answered(Timestamp),
}

/// **Where a call's count and what it served are queued.** Both answer at once; the reads that
/// show a count wait for what was queued with [`Counter::settle`], so a count is never read
/// before it lands.
#[async_trait::async_trait]
pub trait Counter: Send + Sync {
    /// Count one call.
    fn count_call(&self, call: Call, day: CountDay);
    /// Add what a run's answer served on `day`; `run` is the run's public name.
    fn add_served(&self, run: &str, chars: u64, day: CountDay);
    /// Wait until everything queued so far has been written.
    async fn settle(&self);
}

/// One compaction: the total it set back, and when it was recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reset {
    /// The characters the run had been served when the compaction was reported.
    pub total: u64,
    /// When the store recorded the report.
    pub at: Timestamp,
    /// **The day the run was in when it reported**, which is the day it is counted
    /// on. `None` for a run that stated none: it is counted on the day `at` falls
    /// on, in the reader's frame.
    pub day: Option<Date>,
}

/// **What one bot's calls of one verb came to in a week.**
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerbCalls {
    /// Every call, refused or not.
    pub calls: u64,
    /// The calls that were refused.
    pub refused: u64,
    /// The refused calls by the word that says who fixes them. A refusal that
    /// carried no word is in `refused` and in none of these.
    pub by_word: BTreeMap<String, u64>,
    /// Refusals by the closed code carried by the answer.
    pub by_code: BTreeMap<String, u64>,
}

/// **One bot's week.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// The bot.
    pub bot: EntityId,
    /// The ISO year the week belongs to, which is not always the calendar year
    /// of its days.
    pub year: i16,
    /// The ISO week number, from one.
    pub number: i8,
    /// The Monday.
    pub from: Date,
    /// The Sunday.
    pub to: Date,
    /// Runs that began in the week.
    pub runs: u64,
    /// Compactions recorded in the week.
    pub compactions: u64,
    /// The sum of the totals those compactions set back.
    pub served_at_compaction: u64,
    /// What the runs that began in the week were served, over their lives.
    pub served_by_run_start: u64,
    /// What the bot was served on each day of the week that it was served
    /// anything.
    pub served_days: BTreeMap<Date, u64>,
    /// The first day any answer was counted on, for the bot.
    pub served_counted_from: Option<Date>,
    /// The first day any call of the bot was counted.
    pub calls_counted_from: Option<Date>,
    /// The earliest day any change of the bot's runs was dated.
    pub counted_from: Option<Date>,
    /// The calls the bot made in the week, by verb.
    pub verbs: BTreeMap<String, VerbCalls>,
    /// Whether the reader's day is still inside the week.
    pub partial: bool,
}

/// The ISO week a day falls in, as its year, number and Monday.
fn iso_week_of(day: Date) -> (i16, i8, Date) {
    let iso = day.iso_week_date();
    let monday = ISOWeekDate::new(iso.year(), iso.week(), Weekday::Monday)
        .expect("a week of a real day has a Monday")
        .date();
    (iso.year(), iso.week(), monday)
}

/// The record of `bot` for the week `day` falls in, made when it is first asked for.
fn week_in<'a>(
    counted: &'a mut BTreeMap<(EntityId, Date), Week>,
    bot: &EntityId,
    day: Date,
    today: Date,
) -> &'a mut Week {
    let (year, number, from) = iso_week_of(day);
    let to = from
        .checked_add(jiff::Span::new().days(6))
        .expect("a Sunday exists");
    counted.entry((bot.clone(), from)).or_insert_with(|| Week {
        bot: bot.clone(),
        year,
        number,
        from,
        to,
        runs: 0,
        compactions: 0,
        served_at_compaction: 0,
        served_by_run_start: 0,
        served_days: BTreeMap::new(),
        served_counted_from: None,
        calls_counted_from: None,
        counted_from: None,
        verbs: BTreeMap::new(),
        partial: today <= to,
    })
}

/// The first day `days` holds for each bot.
fn first_of(days: impl Iterator<Item = (EntityId, Date)>) -> BTreeMap<EntityId, Date> {
    let mut first = BTreeMap::new();
    for (bot, day) in days {
        first
            .entry(bot)
            .and_modify(|held: &mut Date| *held = day.min(*held))
            .or_insert(day);
    }
    first
}

/// Every bot's weeks, newest first, and within a week by bot. A week in which a
/// bot began no run, reported no compaction and made no call has no record.
///
/// A call and what was served are in the week of the day they were counted on, which the run's
/// own clock named when it was answered.
///
/// `handle` names a bot, `day_of` turns a recorded moment into a day in the frame the reader
/// asked in, and `today` is the reader's own day.
pub fn weeks(
    held: &State,
    handle: &dyn Fn(&ObjectId) -> EntityId,
    day_of: &dyn Fn(Timestamp) -> Date,
    today: Date,
) -> Vec<Week> {
    let mut counted: BTreeMap<(EntityId, Date), Week> = BTreeMap::new();
    let runs: Vec<_> = held
        .all()
        .into_iter()
        .map(|run| (handle(&run.bot), run))
        .collect();
    for (bot, run) in &runs {
        let began = run.started_on.unwrap_or_else(|| day_of(run.started_at));
        let began = week_in(&mut counted, bot, began, today);
        began.runs += 1;
        began.served_by_run_start += run.served_lifetime();
        for reset in &run.resets {
            let on = reset.day.unwrap_or_else(|| day_of(reset.at));
            let compacted = week_in(&mut counted, bot, on, today);
            compacted.compactions += 1;
            compacted.served_at_compaction += reset.total;
        }
        for (day, chars) in &run.served_on {
            *week_in(&mut counted, bot, *day, today)
                .served_days
                .entry(*day)
                .or_default() += chars;
        }
    }
    // A call that belongs to no bot has no record to join.
    let calls = || {
        held.calls()
            .filter_map(|((bot, day, verb, outcome), count)| {
                Some((handle(bot.as_ref()?), *day, verb, outcome, count))
            })
    };
    for (bot, day, verb, outcome, count) in calls() {
        let week = week_in(&mut counted, &bot, day, today);
        tally_calls(&mut week.verbs, verb, outcome, count);
    }
    let dated = runs.iter().flat_map(|(bot, run)| {
        let moments = run.changes.iter().filter_map(|change| change.written_at);
        moments.map(move |at| (bot.clone(), day_of(at)))
    });
    let dated_from = first_of(dated);
    let served = runs
        .iter()
        .flat_map(|(bot, run)| run.served_on.keys().map(move |day| (bot.clone(), *day)));
    let served_from = first_of(served);
    let calls_from = first_of(calls().map(|(bot, day, ..)| (bot, day)));
    let mut all: Vec<Week> = counted.into_values().collect();
    for week in &mut all {
        week.served_counted_from = served_from.get(&week.bot).copied();
        week.calls_counted_from = calls_from.get(&week.bot).copied();
        week.counted_from = dated_from.get(&week.bot).copied();
    }
    all.sort_by(|a, b| b.from.cmp(&a.from).then_with(|| a.bot.cmp(&b.bot)));
    all
}

/// **Add `count` calls that ended `outcome` to the verb's tally.** The one place a
/// call count is folded, for a bot's week and for a run alike.
pub fn tally_calls(
    verbs: &mut BTreeMap<String, VerbCalls>,
    verb: &str,
    outcome: &CallOutcome,
    count: u64,
) {
    let held = verbs.entry(verb.to_string()).or_default();
    held.calls += count;
    if let CallOutcome::Refused { fix_by, code } = outcome {
        held.refused += count;
        if let Some(code) = code {
            *held.by_code.entry(code.clone()).or_default() += count;
        }
        if let Some(word) = fix_by {
            *held.by_word.entry(word.clone()).or_default() += count;
        }
    }
}

/// **What one run called**, by verb.
pub fn run_verbs(run: &crate::log::sessions::Run) -> BTreeMap<String, VerbCalls> {
    let mut verbs = BTreeMap::new();
    for ((verb, outcome), count) in &run.calls {
        tally_calls(&mut verbs, verb, outcome, *count);
    }
    verbs
}

/// **How many calls were made and how many of them were refused**, over every
/// verb.
pub fn call_totals(verbs: &BTreeMap<String, VerbCalls>) -> (u64, u64) {
    (
        verbs.values().map(|verb| verb.calls).sum(),
        verbs.values().map(|verb| verb.refused).sum(),
    )
}

/// **The call counts as fields.** The two totals are there once a call was made;
/// a verb never called has no key, and neither has a word that never fixed one of
/// its refusals.
pub fn call_fields(verbs: &BTreeMap<String, VerbCalls>) -> Vec<(String, String)> {
    if verbs.is_empty() {
        return Vec::new();
    }
    let (total, refused) = call_totals(verbs);
    let mut fields = vec![
        (CALLS.to_string(), total.to_string()),
        (REFUSED.to_string(), refused.to_string()),
    ];
    for (name, verb) in verbs {
        fields.push((format!("{CALLS}_{name}"), verb.calls.to_string()));
        if verb.refused > 0 {
            fields.push((format!("{REFUSED}_{name}"), verb.refused.to_string()));
        }
        for (code, count) in &verb.by_code {
            fields.push((format!("{REFUSED}_{name}_code_{code}"), count.to_string()));
        }
        for (word, count) in &verb.by_word {
            fields.push((format!("{REFUSED}_{name}_{word}"), count.to_string()));
        }
    }
    fields
}

impl Week {
    /// The call counts of the week as fields: see [`call_fields`].
    fn call_fields(&self) -> Vec<(String, String)> {
        call_fields(&self.verbs)
    }

    /// The handle the record answers to: `usage:<bot>-<year>-w<week>`.
    pub fn handle(&self) -> EntityId {
        EntityId::new(
            EntityKind::USAGE,
            format!("{}-{}-w{:02}", self.bot.slug(), self.year, self.number),
        )
    }

    /// The record as a document the query can select: owned by its bot, a child
    /// of it, holding the numbers as fields.
    pub fn projected(&self) -> DocScan {
        let id = self.handle();
        let fields: BTreeMap<String, String> = [
            (WEEK, format!("{}-W{:02}", self.year, self.number)),
            (FROM, self.from.to_string()),
            (TO, self.to.to_string()),
            (RUNS, self.runs.to_string()),
            (COMPACTIONS, self.compactions.to_string()),
            (SERVED_AT_COMPACTION, self.served_at_compaction.to_string()),
            (
                SERVED_CHARS,
                self.served_days.values().sum::<u64>().to_string(),
            ),
            (SERVED_BASIS, DAY.to_string()),
            (SERVED_BY_RUN_START, self.served_by_run_start.to_string()),
            (PARTIAL, self.partial.to_string()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .chain(
            self.counted_from
                .map(|day| (COUNTED_FROM.to_string(), day.to_string())),
        )
        .chain(
            self.served_counted_from
                .map(|day| (SERVED_COUNTED_FROM.to_string(), day.to_string())),
        )
        .chain(
            self.calls_counted_from
                .map(|day| (CALLS_COUNTED_FROM.to_string(), day.to_string())),
        )
        .chain(
            self.served_days
                .iter()
                .map(|(day, chars)| (format!("{SERVED_ON}{day}"), chars.to_string())),
        )
        .chain(self.call_fields())
        .collect();
        DocScan {
            doc_id: id.as_str().to_string(),
            title: format!("{} {}-W{:02}", self.bot, self.year, self.number),
            prose: String::new(),
            entity: Some(Entity {
                folded_names: Vec::new(),
                name: format!("{} usage, week {}-W{:02}", self.bot, self.year, self.number),
                id,
                kind: EntityKind::USAGE,
                aliases: Vec::new(),
                source: "jojobot".to_string(),
                crm: None,
                // **The bot owns its weeks**, so the tree already says whose
                // they are and no second copy has to be kept in step.
                parent: Some(self.bot.clone()),
                boot: Default::default(),
                merged_into: None,
                badge: None,
                archived: None,
            }),
            facts: Vec::new(),
            fields,
            owner: Some(self.bot.clone()),
            field_links: Default::default(),
            unmapped: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::sessions::{
        Imported, ImportedHistory, SessionEvent, Started, UsageKey, Window,
    };
    use crate::log::{RunId, SessionCardId};
    use crate::session::history::ChangeKind;

    fn day(text: &str) -> Date {
        text.parse().expect("a test day")
    }

    fn at(text: &str) -> Timestamp {
        format!("{text}T12:00:00Z").parse().expect("a test moment")
    }

    fn in_utc(moment: Timestamp) -> Date {
        moment.to_zoned(jiff::tz::TimeZone::UTC).date()
    }

    /// What a case says of one run.
    #[derive(Clone)]
    struct RunUsage {
        bot: String,
        began: Date,
        served_chars: u64,
        resets: Vec<(u64, Timestamp)>,
        /// When the store dated its first change of the run, if it dated any.
        dated_from: Option<Timestamp>,
    }

    fn run(bot: &str, began: &str, served: u64, resets: &[(u64, &str)]) -> RunUsage {
        RunUsage {
            bot: format!("bot:{bot}"),
            began: day(began),
            served_chars: served,
            resets: resets
                .iter()
                .map(|(total, when)| (*total, at(when)))
                .collect(),
            dated_from: resets.first().map(|(_, when)| at(when)),
        }
    }

    /// A run a store from before the log held.
    fn image(name: usize, of: &RunUsage, served_days: Vec<(Date, u64)>) -> SessionEvent {
        let change = |(ordinal, kind, value, at): (u64, ChangeKind, Option<u64>, Timestamp)| {
            ImportedHistory {
                ordinal,
                kind: Some(kind.as_token().into()),
                value: value.map(|value| value.to_string()),
                at: Some(at),
            }
        };
        let first = of.dated_from.map(|at| (0, ChangeKind::Focus, None, at));
        let resets = of
            .resets
            .iter()
            .zip(1..)
            .map(|((total, at), n)| (n, ChangeKind::ServedReset, Some(*total), *at));
        SessionEvent::SessionImported(Box::new(Imported {
            started: Started {
                run: RunId(format!("run{name:03}")),
                card: SessionCardId(format!("run{name:03}")),
                bot: ObjectId(of.bot.clone()),
                focus: "working".into(),
                started_at: at(&of.began.to_string()),
                timezone: None,
                started_on: None,
            },
            stored_sid: None,
            state: crate::session::SessionState::Active,
            agent: None,
            stated_day: None,
            window: Window::Closed,
            charter_told: None,
            displaced_by: None,
            key: None,
            entries: Vec::new(),
            history: first.into_iter().chain(resets).map(change).collect(),
            unreadable: Vec::new(),
            served_total: of.served_chars,
            served_days,
        }))
    }

    /// The weeks of the runs, the calls and the served days a case names.
    fn weeks(
        runs: &[RunUsage],
        calls: &[SessionEvent],
        served: &[(String, Date, u64)],
        day_of: &dyn Fn(Timestamp) -> Date,
        today: Date,
    ) -> Vec<Week> {
        // Characters are served to a run. One that a case does not name began long before.
        let served = served.iter().map(|(bot, on, chars)| {
            let long_ago = RunUsage {
                bot: bot.clone(),
                ..run("", "2026-01-05", 0, &[])
            };
            (long_ago, vec![(*on, *chars)])
        });
        let runs = runs
            .iter()
            .cloned()
            .map(|run| (run, Vec::new()))
            .chain(served);
        let runs = runs
            .enumerate()
            .map(|(name, (run, days))| image(name, &run, days));
        let mut held = State::default();
        runs.chain(calls.iter().cloned())
            .for_each(|event| held.apply(&event).expect("a run or a count"));
        super::weeks(&held, &|bot| EntityId(bot.0.clone()), day_of, today)
    }

    fn week_of<'a>(all: &'a [Week], bot: &str, from: &str) -> &'a Week {
        all.iter()
            .find(|w| w.bot.as_str() == format!("bot:{bot}") && w.from == day(from))
            .unwrap_or_else(|| panic!("no week of {bot} from {from}: {all:?}"))
    }

    /// A run counts in the week it began and a compaction in the week it was
    /// recorded, and the two can differ for one run.
    #[test]
    fn a_run_and_its_compaction_count_in_their_own_weeks() {
        // Monday 2026-10-05 starts ISO week 41; Monday 2026-10-12 starts week 42.
        let runs = [run("bart", "2026-10-07", 40, &[(100, "2026-10-14")])];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-20"));
        let began = week_of(&all, "bart", "2026-10-05");
        assert_eq!((began.number, began.runs, began.compactions), (41, 1, 0));
        let compacted = week_of(&all, "bart", "2026-10-12");
        assert_eq!(
            (compacted.number, compacted.runs, compacted.compactions),
            (42, 0, 1)
        );
        assert_eq!(compacted.served_at_compaction, 100);
        assert_eq!(all.len(), 2, "a week nothing happened in has no record");
    }

    /// What a run was served is its current total plus every total a compaction
    /// set back, counted in the week it began.
    #[test]
    fn served_is_the_whole_life_of_a_run_counted_where_it_began() {
        let runs = [run(
            "bart",
            "2026-10-07",
            40,
            &[(100, "2026-10-08"), (30, "2026-10-14")],
        )];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-20"));
        assert_eq!(week_of(&all, "bart", "2026-10-05").served_by_run_start, 170);
        assert_eq!(week_of(&all, "bart", "2026-10-12").served_by_run_start, 0);
    }

    /// Several runs of several bots add up per bot and per week.
    #[test]
    fn bots_and_runs_add_up_separately() {
        let runs = [
            run("bart", "2026-10-06", 10, &[]),
            run("bart", "2026-10-09", 20, &[(5, "2026-10-09")]),
            run("marge", "2026-10-06", 7, &[]),
        ];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-20"));
        let bart = week_of(&all, "bart", "2026-10-05");
        assert_eq!(
            (bart.runs, bart.compactions, bart.served_by_run_start),
            (2, 1, 35)
        );
        let marge = week_of(&all, "marge", "2026-10-05");
        assert_eq!(
            (marge.runs, marge.compactions, marge.served_by_run_start),
            (1, 0, 7)
        );
    }

    /// The week belongs to the ISO year, not the calendar year: the first days
    /// of January 2027 are in week 53 of 2026.
    #[test]
    fn the_week_follows_the_iso_year() {
        let runs = [run("bart", "2027-01-02", 1, &[])];
        let all = weeks(&runs, &[], &[], &in_utc, day("2027-01-20"));
        let w = week_of(&all, "bart", "2026-12-28");
        assert_eq!((w.year, w.number), (2026, 53));
        assert_eq!(w.to, day("2027-01-03"));
        assert_eq!(w.handle().as_str(), "usage:bart-2026-w53");
    }

    /// A week is partial until the reader's day has passed its Sunday, and the
    /// reader's day is the only thing that decides it.
    #[test]
    fn the_open_week_is_partial_against_the_readers_day() {
        let runs = [run("bart", "2026-10-07", 1, &[])];
        let on = |today: &str| weeks(&runs, &[], &[], &in_utc, day(today))[0].partial;
        assert!(on("2026-10-07"), "inside the week");
        assert!(on("2026-10-11"), "on its Sunday the week is still open");
        assert!(!on("2026-10-12"), "the Monday after closes it");
        assert!(on("2026-10-01"), "a reader before the week sees it open");
    }

    /// The first day the store dated any change of the bot's runs is named, so
    /// a reader knows from when the counts can be trusted.
    #[test]
    fn counted_from_is_the_earliest_dated_change_of_the_bot() {
        let mut early = run("bart", "2026-10-06", 1, &[]);
        early.dated_from = Some(at("2026-10-03"));
        let late = run("bart", "2026-10-13", 1, &[(9, "2026-10-14")]);
        let undated = run("marge", "2026-10-06", 1, &[]);
        let all = weeks(
            &[early, late, undated],
            &[],
            &[],
            &in_utc,
            day("2026-10-20"),
        );
        assert_eq!(
            week_of(&all, "bart", "2026-10-12").counted_from,
            Some(day("2026-10-03"))
        );
        assert_eq!(week_of(&all, "marge", "2026-10-05").counted_from, None);
    }

    /// Newest week first, and the bots of one week in handle order.
    #[test]
    fn weeks_come_newest_first_then_by_bot() {
        let runs = [
            run("marge", "2026-10-06", 1, &[]),
            run("bart", "2026-10-13", 1, &[]),
            run("bart", "2026-10-06", 1, &[]),
        ];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-20"));
        let order: Vec<_> = all
            .iter()
            .map(|w| (w.from.to_string(), w.bot.as_str().to_string()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("2026-10-12".to_string(), "bot:bart".to_string()),
                ("2026-10-05".to_string(), "bot:bart".to_string()),
                ("2026-10-05".to_string(), "bot:marge".to_string()),
            ]
        );
    }

    /// The record reads as an object of its own kind, a child of its bot, owned
    /// by that bot, holding every number as a field the query can filter on.
    #[test]
    fn the_projection_is_an_object_of_the_bot() {
        let runs = [run("bart", "2026-10-07", 40, &[(100, "2026-10-14")])];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-14"));
        let doc = week_of(&all, "bart", "2026-10-12").projected();
        let entity = doc.entity.as_ref().expect("a usage record is an entity");
        assert_eq!(entity.id.as_str(), "usage:bart-2026-w42");
        assert_eq!(entity.kind, EntityKind::USAGE);
        assert_eq!(
            entity.parent.as_ref().map(EntityId::as_str),
            Some("bot:bart")
        );
        assert_eq!(doc.owner.as_ref().map(EntityId::as_str), Some("bot:bart"));
        let field = |key: &str| doc.fields.get(key).map(String::as_str);
        assert_eq!(field(WEEK), Some("2026-W42"));
        assert_eq!(field(FROM), Some("2026-10-12"));
        assert_eq!(field(TO), Some("2026-10-18"));
        assert_eq!(field(RUNS), Some("0"));
        assert_eq!(field(COMPACTIONS), Some("1"));
        assert_eq!(field(SERVED_AT_COMPACTION), Some("100"));
        assert_eq!(field(SERVED_CHARS), Some("0"));
        assert_eq!(field(SERVED_BASIS), Some(DAY));
        assert_eq!(field(SERVED_BY_RUN_START), Some("0"));
        assert_eq!(field(COUNTED_FROM), Some("2026-10-14"));
        assert_eq!(field(PARTIAL), Some("true"));
        assert!(doc.facts.is_empty(), "a computed record holds no claims");
    }

    fn counted(
        bot: Option<&str>,
        on: &str,
        verb: &str,
        outcome: CallOutcome,
        count: u64,
    ) -> SessionEvent {
        let (kept, word, code) = outcome.tokens();
        let said = |word: &str| (!word.is_empty()).then(|| word.to_string());
        let key = UsageKey {
            bot: bot.map(|bot| ObjectId(format!("bot:{bot}"))),
            run: None,
            day: day(on),
            verb: verb.to_string(),
            outcome: kept.into(),
            fix_by: said(word),
            code: said(code),
        };
        SessionEvent::UsageCounted {
            key,
            increments: count,
        }
    }

    fn refused(word: Option<&str>) -> CallOutcome {
        CallOutcome::Refused {
            fix_by: word.map(str::to_string),
            code: None,
        }
    }

    /// A call counts in the week of the day it was counted under, for the bot
    /// that made it, and a bot with no run that week still has the record.
    #[test]
    fn calls_count_in_the_week_of_their_day_for_their_bot() {
        let calls = [
            counted(Some("bart"), "2026-10-11", "recall", CallOutcome::Landed, 2),
            counted(Some("bart"), "2026-10-12", "recall", CallOutcome::Landed, 5),
            counted(
                Some("marge"),
                "2026-10-12",
                "recall",
                CallOutcome::Landed,
                1,
            ),
        ];
        let all = weeks(&[], &calls, &[], &in_utc, day("2026-10-20"));
        let calls_of = |bot: &str, from: &str| week_of(&all, bot, from).verbs["recall"].calls;
        assert_eq!(calls_of("bart", "2026-10-05"), 2, "Sunday is week 41");
        assert_eq!(calls_of("bart", "2026-10-12"), 5, "Monday is week 42");
        assert_eq!(calls_of("marge", "2026-10-12"), 1);
        assert_eq!(all.len(), 3);
    }

    /// A refusal counts as a call and as a refusal, under the word that says who
    /// fixes it; a refusal with no word is counted in no word.
    #[test]
    fn a_refusal_is_a_call_and_a_refusal_under_its_word() {
        let calls = [
            counted(
                Some("bart"),
                "2026-10-14",
                "capture",
                CallOutcome::Landed,
                4,
            ),
            counted(
                Some("bart"),
                "2026-10-14",
                "capture",
                refused(Some("change")),
                2,
            ),
            counted(
                Some("bart"),
                "2026-10-15",
                "capture",
                refused(Some("retry")),
                1,
            ),
            counted(Some("bart"), "2026-10-15", "capture", refused(None), 3),
        ];
        let all = weeks(&[], &calls, &[], &in_utc, day("2026-10-20"));
        let capture = &week_of(&all, "bart", "2026-10-12").verbs["capture"];
        assert_eq!((capture.calls, capture.refused), (10, 6));
        assert_eq!(capture.by_word["change"], 2);
        assert_eq!(capture.by_word["retry"], 1);
        assert!(!capture.by_word.contains_key("person"));
    }

    /// A call that carried no session belongs to no bot, so it opens no record.
    #[test]
    fn a_call_with_no_bot_joins_no_week() {
        let calls = [counted(
            None,
            "2026-10-14",
            "start_here",
            CallOutcome::Landed,
            9,
        )];
        assert!(weeks(&[], &calls, &[], &in_utc, day("2026-10-20")).is_empty());
    }

    /// The counts are fields the query can filter on: totals once the bot made a
    /// call, a key per verb called, and a key per word that fixed a refusal.
    #[test]
    fn the_call_counts_are_fields_of_the_record() {
        let calls = [
            counted(Some("bart"), "2026-10-14", "recall", CallOutcome::Landed, 1),
            counted(
                Some("bart"),
                "2026-10-14",
                "capture",
                CallOutcome::Landed,
                1,
            ),
            counted(
                Some("bart"),
                "2026-10-14",
                "capture",
                refused(Some("change")),
                1,
            ),
        ];
        let all = weeks(&[], &calls, &[], &in_utc, day("2026-10-14"));
        let doc = week_of(&all, "bart", "2026-10-12").projected();
        let field = |key: &str| doc.fields.get(key).map(String::as_str);
        assert_eq!(field(CALLS), Some("3"));
        assert_eq!(field(REFUSED), Some("1"));
        assert_eq!(field("calls_recall"), Some("1"));
        assert_eq!(field("calls_capture"), Some("2"));
        assert_eq!(field("refused_capture"), Some("1"));
        assert_eq!(field("refused_capture_change"), Some("1"));
        assert_eq!(field("refused_recall"), None);
        assert_eq!(field("refused_capture_retry"), None);
        assert_eq!(field("calls_journal"), None);
    }

    /// A week the bot made no call in holds no call key at all, so a reader
    /// cannot take a missing count for a count of none.
    #[test]
    fn a_week_with_no_calls_carries_no_call_fields() {
        let runs = [run("bart", "2026-10-07", 40, &[])];
        let all = weeks(&runs, &[], &[], &in_utc, day("2026-10-14"));
        let doc = week_of(&all, "bart", "2026-10-05").projected();
        assert!(doc.fields.keys().all(|key| !key.starts_with("calls")));
        assert!(!doc.fields.contains_key(REFUSED));
    }

    /// The two tokens a store keeps read back as the outcome they came from, and
    /// a pair no call makes reads as nothing.
    #[test]
    fn an_outcome_survives_its_tokens() {
        for outcome in [CallOutcome::Landed, refused(Some("person")), refused(None)] {
            let (kept, word, code) = outcome.tokens();
            assert_eq!(CallOutcome::from_tokens(kept, word, code), Some(outcome));
        }
        assert_eq!(CallOutcome::from_tokens("landed", "retry", ""), None);
        assert_eq!(CallOutcome::from_tokens("lost", "", ""), None);
    }

    fn served(bot: &str, on: &str, chars: u64) -> (String, Date, u64) {
        (format!("bot:{bot}"), day(on), chars)
    }

    /// Served characters count in the week of the day they were served, whatever
    /// week the run began in, and a bot with no run in the week still has the
    /// record.
    #[test]
    fn served_counts_on_its_own_day_in_that_days_week() {
        let runs = [run("bart", "2026-10-11", 90, &[])];
        let served = [
            served("bart", "2026-10-11", 40),
            served("bart", "2026-10-12", 50),
            served("bart", "2026-10-12", 7),
            served("marge", "2026-10-12", 3),
        ];
        let all = weeks(&runs, &[], &served, &in_utc, day("2026-10-20"));
        let sunday = week_of(&all, "bart", "2026-10-05");
        assert_eq!(sunday.served_days.get(&day("2026-10-11")), Some(&40));
        assert_eq!(sunday.served_days.len(), 1);
        let monday = week_of(&all, "bart", "2026-10-12");
        assert_eq!(monday.served_days.get(&day("2026-10-12")), Some(&57));
        assert_eq!(monday.runs, 0, "no run began in the week it was served in");
        assert_eq!(week_of(&all, "marge", "2026-10-12").served_days.len(), 1);
        // The run's whole life is still counted where it began.
        assert_eq!(sunday.served_by_run_start, 90);
    }

    /// The week's total is the sum of its days, a day served nothing has no key,
    /// and the first day anything was counted for the bot is named on its record.
    #[test]
    fn the_projection_names_each_served_day_and_where_the_count_starts() {
        let served = [
            served("bart", "2026-10-12", 50),
            served("bart", "2026-10-14", 7),
            served("marge", "2026-10-06", 3),
        ];
        let all = weeks(&[], &[], &served, &in_utc, day("2026-10-20"));
        let doc = week_of(&all, "bart", "2026-10-12").projected();
        let field = |key: &str| doc.fields.get(key).map(String::as_str);
        assert_eq!(field(SERVED_CHARS), Some("57"));
        assert_eq!(field("served_2026-10-12"), Some("50"));
        assert_eq!(field("served_2026-10-14"), Some("7"));
        assert_eq!(field("served_2026-10-13"), None);
        assert_eq!(field(SERVED_BASIS), Some(DAY));
        assert_eq!(field(SERVED_COUNTED_FROM), Some("2026-10-12"));
    }

    /// **The calls count from the first day a call of the bot itself was
    /// counted**, in every week of the bot, whatever another bot's calls started
    /// on. A bot that made no counted call has no start to name, and a call that
    /// belongs to no bot starts nothing.
    #[test]
    fn each_bot_names_the_day_its_own_calls_count_from() {
        let runs = [run("lisa", "2026-10-13", 0, &[])];
        let calls = [
            counted(Some("bart"), "2026-10-06", "recall", CallOutcome::Landed, 1),
            counted(Some("marge"), "2026-10-14", "capture", refused(None), 2),
            counted(Some("bart"), "2026-10-15", "recall", CallOutcome::Landed, 4),
            counted(None, "2026-10-01", "recall", CallOutcome::Landed, 9),
        ];
        let all = weeks(&runs, &calls, &[], &in_utc, day("2026-10-20"));
        let from = |bot: &str, week: &str| week_of(&all, bot, week).calls_counted_from;
        assert_eq!(from("bart", "2026-10-05"), Some(day("2026-10-06")));
        assert_eq!(from("bart", "2026-10-12"), Some(day("2026-10-06")));
        assert_eq!(from("marge", "2026-10-12"), Some(day("2026-10-14")));
        assert_eq!(from("lisa", "2026-10-12"), None);
        let named = week_of(&all, "marge", "2026-10-12").projected();
        assert_eq!(
            named.fields.get(CALLS_COUNTED_FROM).map(String::as_str),
            Some("2026-10-14")
        );
        let never = week_of(&all, "lisa", "2026-10-12").projected();
        assert!(!never.fields.contains_key(CALLS_COUNTED_FROM));
    }

    /// The count starts on the first day the bot itself was served, in every
    /// week of the bot, and a bot never served has no start to name.
    #[test]
    fn each_bot_names_the_day_its_own_count_starts() {
        let runs = [run("lisa", "2026-10-13", 0, &[])];
        let served = [
            served("bart", "2026-10-06", 3),
            served("marge", "2026-10-14", 5),
            served("bart", "2026-10-15", 9),
        ];
        let all = weeks(&runs, &[], &served, &in_utc, day("2026-10-20"));
        let from = |bot: &str, week: &str| week_of(&all, bot, week).served_counted_from;
        assert_eq!(from("bart", "2026-10-05"), Some(day("2026-10-06")));
        assert_eq!(from("bart", "2026-10-12"), Some(day("2026-10-06")));
        assert_eq!(from("marge", "2026-10-12"), Some(day("2026-10-14")));
        assert_eq!(from("lisa", "2026-10-12"), None);
        let doc = week_of(&all, "lisa", "2026-10-12").projected();
        assert!(!doc.fields.contains_key(SERVED_COUNTED_FROM));
    }
}
