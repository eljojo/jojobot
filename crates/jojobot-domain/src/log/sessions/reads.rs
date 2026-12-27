//! Family reads expose permanent owners. Address resolution belongs to the caller's graph join.

use super::{State, Unreadable, UsageKey, Verifier, Window};
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::session::{
    EntryId, JournalEntry, MINTED_NOTE_KEPT, RetiredBy, SessionError, SessionState,
    history::{ChangeKind, SessionChange, Wording},
};
use crate::usage::{CallOutcome, Reset};
use jiff::Timestamp;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetiredVerifier {
    pub verifier: Verifier,
    pub by: RetiredBy,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyTrail {
    pub retired: Option<RetiredVerifier>,
    pub taken_at: Option<Timestamp>,
    /// The day the run stated when a resume took it back: a resume is a beat on that day.
    pub taken_on: Option<jiff::civil::Date>,
    pub displaced_by: Option<RunId>,
}

/// An internal read model, deliberately not a serde response containing verifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub run: RunId,
    pub id: SessionCardId,
    /// The public name the run was minted with; `None` for a card written before names were kept.
    pub sid: Option<String>,
    pub bot: ObjectId,
    pub agent: Option<String>,
    pub focus: String,
    pub started_at: Timestamp,
    pub state: SessionState,
    pub entries: Vec<JournalEntry>,
    pub timezone: Option<String>,
    pub started_on: Option<jiff::civil::Date>,
    pub stated_day: Option<jiff::civil::Date>,
    pub served_chars: u64,
    pub window: Window,
    pub charter_told_at: Option<Timestamp>,
    pub key_trail: KeyTrail,
}

impl Run {
    /// The newest moment the run has to show for itself: an entry, or the moment a resume took
    /// the run back, which is a write.
    pub fn last_beat(&self) -> Timestamp {
        crate::session::history::last_beat(
            self.started_at,
            self.entries
                .iter()
                .map(|e| (e.at, e.touched))
                .chain(self.key_trail.taken_at.map(|at| (at, None))),
        )
    }
    pub fn closing_entry(&self) -> Option<&JournalEntry> {
        self.entries.iter().rev().find(|e| e.closing).or_else(|| {
            self.entries
                .iter()
                .rev()
                .find(|e| e.closing_focus.is_some())
        })
    }
    pub fn wrapped_at(&self) -> Timestamp {
        self.closing_entry()
            .map_or_else(|| self.last_beat(), |e| e.at)
    }
    /// The newest day a beat states, or the day the run says it began on. The day the run states
    /// is not a beat.
    pub fn last_beat_on(&self) -> Option<jiff::civil::Date> {
        beat_day(&self.entries, self.started_on, self.key_trail.taken_on)
    }
    /// The state this run reads in: a run stored active that went quiet reads abandoned.
    ///
    /// `frame` is the day the caller states, if it does; without one the run is judged by the
    /// day it states itself, and without that by the clock.
    pub fn read_state(&self, now: Timestamp, frame: Option<jiff::civil::Date>) -> SessionState {
        crate::session::read_state(
            self.state,
            self.last_beat(),
            self.last_beat_on(),
            frame.or(self.stated_day),
            now,
        )
    }
    /// Whether the run is stored active and has gone quiet.
    pub fn is_stale(&self, now: Timestamp, frame: Option<jiff::civil::Date>) -> bool {
        self.read_state(now, frame) != self.state
    }
    /// Whether a boot should offer this run back: an abandoned one that stopped recently.
    pub fn is_offerable(&self, now: Timestamp, frame: Option<jiff::civil::Date>) -> bool {
        if self.state != SessionState::Abandoned {
            return false;
        }
        match (frame.or(self.stated_day), self.last_beat_on()) {
            (Some(today), Some(last)) => today <= crate::session::still_offered_until(last),
            _ => now.duration_since(self.last_beat()) < crate::session::OFFER_ABANDONED_WITHIN,
        }
    }
    pub fn takes_writes(&self) -> bool {
        self.state == SessionState::Active
            || (self.state == SessionState::Wrapped && matches!(self.window, Window::Open(_)))
    }
    /// When a wrap's window ends: the window's hours after the wrap. `None` on a run that holds
    /// no window.
    pub fn window_ends_at(&self) -> Option<Timestamp> {
        if self.window == Window::Closed {
            return None;
        }
        self.wrapped_at()
            .checked_add(jiff::SignedDuration::from_hours(
                crate::session::WRAP_WINDOW_HOURS,
            ))
            .ok()
    }
    pub fn window_lapsed_at(&self, now: Timestamp) -> bool {
        self.state == SessionState::Wrapped
            && self.window != Window::Closed
            && self
                .wrapped_at()
                .checked_add(jiff::SignedDuration::from_hours(
                    crate::session::WRAP_WINDOW_HOURS,
                ))
                .is_ok_and(|end| now >= end)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub run: RunId,
    pub id: SessionCardId,
    /// The public name the run was minted with; `None` for a card written before names were kept.
    pub sid: Option<String>,
    pub bot: ObjectId,
    pub focus: String,
    pub started_at: Timestamp,
    pub started_on: Option<jiff::civil::Date>,
    pub state: SessionState,
    pub entry_count: usize,
    pub last_beat: Timestamp,
    pub last_beat_on: Option<jiff::civil::Date>,
    /// The day the run last stated it is in, the frame it is judged in.
    pub stated_day: Option<jiff::civil::Date>,
    pub served_chars: u64,
    pub compactions: u64,
    pub served_set_back: u64,
}

/// The day a resume last took the run back on, as [`Run::last_beat_on`] reads it.
fn taken_on_of(state: &State, run: &RunId) -> Option<jiff::civil::Date> {
    state.keys.get(run).and_then(|k| k.taken_on)
}

/// The newest moment a stored run has to show for itself, as [`Run::last_beat`] reads it.
fn last_beat_of(state: &State, run: &RunId, row: &super::state::Row) -> Timestamp {
    crate::session::history::last_beat(
        row.started.started_at,
        row.entries.iter().map(|e| (e.at, e.touched)).chain(
            state
                .keys
                .get(run)
                .and_then(|k| k.taken_at)
                .map(|at| (at, None)),
        ),
    )
}

/// The newest day a beat states, or the day the run says it began on. A resume is a beat on the
/// day it stated; the day a run states on its own is not.
fn beat_day(
    entries: &[JournalEntry],
    started_on: Option<jiff::civil::Date>,
    taken_on: Option<jiff::civil::Date>,
) -> Option<jiff::civil::Date> {
    let newest = entries.iter().filter_map(|e| e.on).max();
    newest.max(taken_on).or(started_on)
}

impl Summary {
    /// The state this run reads in: a run stored active that went quiet reads abandoned.
    pub fn read_state(&self, now: Timestamp, frame: Option<jiff::civil::Date>) -> SessionState {
        crate::session::read_state(
            self.state,
            self.last_beat,
            self.last_beat_on,
            frame.or(self.stated_day),
            now,
        )
    }

    /// The name the run answers to: its public name, else its card id. Its calls are counted under it.
    pub fn run_name(&self) -> &str {
        self.sid.as_deref().unwrap_or(self.id.0.as_str())
    }

    /// Everything the run was served: since its last compaction, plus what its compactions set back.
    pub fn served_lifetime(&self) -> u64 {
        crate::usage::lifetime_served(self.served_chars, self.served_set_back)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub run: RunId,
    pub bot: ObjectId,
    pub started_at: Timestamp,
    pub started_on: Option<jiff::civil::Date>,
    pub served_chars: u64,
    pub resets: Vec<Reset>,
    pub dated_from: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharterNotice {
    pub by: ObjectId,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageCount {
    pub key: UsageKey,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCount {
    pub run: RunId,
    pub verb: String,
    pub outcome: CallOutcome,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedDay {
    pub run: RunId,
    pub card: SessionCardId,
    pub bot: ObjectId,
    pub day: jiff::civil::Date,
    pub chars: u64,
}

pub(super) fn missing(run: &RunId) -> SessionError {
    SessionError::UnknownSession {
        attempted: run.0.clone(),
    }
}

pub fn session(state: &State, run: &RunId) -> Result<Run, SessionError> {
    let row = state.runs.get(run).ok_or_else(|| missing(run))?;
    let key = state.keys.get(run);
    Ok(Run {
        run: run.clone(),
        id: row.started.card.clone(),
        sid: public_name(state, run).map(str::to_string),
        bot: row.started.bot.clone(),
        agent: row.agent.clone(),
        focus: row.started.focus.clone(),
        started_at: row.started.started_at,
        state: row.state,
        entries: row.entries.clone(),
        timezone: row.started.timezone.clone(),
        started_on: row.started.started_on,
        stated_day: row.stated_day,
        served_chars: state.total(run).map_err(|e| SessionError::Unreadable {
            what: e.to_string(),
        })?,
        window: row.window.clone(),
        charter_told_at: row.charter_told,
        key_trail: KeyTrail {
            retired: key
                .and_then(|k| k.retired.as_ref())
                .map(|(verifier, by, at)| RetiredVerifier {
                    verifier: verifier.clone(),
                    by: *by,
                    at: *at,
                }),
            taken_at: key.and_then(|k| k.taken_at),
            taken_on: key.and_then(|k| k.taken_on),
            displaced_by: row.displaced_by.clone(),
        },
    })
}

/// **What a run says**, borrowed: its beats, what it works on, and whose run it is.
pub struct Chronicle<'a> {
    pub run: &'a RunId,
    pub card: &'a SessionCardId,
    pub bot: &'a ObjectId,
    pub focus: &'a str,
    pub entries: &'a [JournalEntry],
}

fn told<'a>((run, row): (&'a RunId, &'a super::state::Row)) -> Chronicle<'a> {
    Chronicle {
        run,
        card: &row.started.card,
        bot: &row.started.bot,
        focus: &row.started.focus,
        entries: &row.entries,
    }
}

pub fn chronicle<'a>(state: &'a State, run: &RunId) -> Option<Chronicle<'a>> {
    state.runs.get_key_value(run).map(told)
}

pub fn chronicles(state: &State) -> impl Iterator<Item = Chronicle<'_>> {
    state.runs.iter().map(told)
}

pub fn session_by_card(state: &State, card: &SessionCardId) -> Result<Run, SessionError> {
    crate::session::validate_session_id(&crate::session::SessionId(card.0.clone()))?;
    let run = state
        .cards
        .get(card)
        .ok_or_else(|| SessionError::UnknownSession {
            attempted: card.0.clone(),
        })?;
    session(state, run)
}

/// A card identity takes precedence over an equal public run name.
pub fn run_named(state: &State, name: &str) -> Result<Option<Run>, SessionError> {
    let run = state
        .cards
        .get(&SessionCardId(name.into()))
        .cloned()
        .unwrap_or_else(|| RunId(name.into()));
    if state.runs.contains_key(&run) {
        session(state, &run).map(Some)
    } else {
        Ok(None)
    }
}

fn ordered(state: &State) -> Vec<(&RunId, &super::state::Row)> {
    let mut rows: Vec<_> = state.runs.iter().collect();
    rows.sort_by(|(_, a), (_, b)| {
        (b.started.started_at, &b.started.card).cmp(&(a.started.started_at, &a.started.card))
    });
    rows
}

pub fn all_sessions(state: &State) -> Result<Vec<Run>, SessionError> {
    ordered(state)
        .iter()
        .map(|(r, _)| session(state, r))
        .collect()
}

pub fn sessions_of(state: &State, bot: &ObjectId) -> Result<Vec<Run>, SessionError> {
    ordered(state)
        .iter()
        .filter(|(_, row)| &row.started.bot == bot)
        .map(|(r, _)| session(state, r))
        .collect()
}

/// Hashes and wrap verifiers never enter the public history projection.
pub fn session_history(state: &State, run: &RunId) -> Result<Vec<SessionChange>, SessionError> {
    let row = state.runs.get(run).ok_or_else(|| missing(run))?;
    let mut records: Vec<_> = row
        .history
        .iter()
        .map(|h| SessionChange {
            ordinal: h.ordinal as usize,
            changed: h.kind.as_deref().and_then(ChangeKind::from_token),
            value: h.value.clone(),
            written_at: h.at,
        })
        .collect();
    records.extend(
        state
            .unreadable
            .iter()
            .filter(|u| &u.run == run)
            .map(|u| SessionChange {
                ordinal: u.ordinal as usize,
                changed: None,
                value: None,
                written_at: u.at,
            }),
    );
    records.sort_by_key(|h| h.ordinal);
    Ok(records)
}

pub fn journal_history(
    state: &State,
    run: &RunId,
    entry: &EntryId,
) -> Result<Vec<Wording>, SessionError> {
    let row = state.runs.get(run).ok_or_else(|| missing(run))?;
    let current = row.entries.iter().find(|e| &e.id == entry).map(|e| &e.text);
    Ok(row
        .wordings
        .get(entry)
        .into_iter()
        .flatten()
        .map(|w| Wording {
            revision: w.ordinal as usize,
            text: w.text.as_ref().or(current).cloned().unwrap_or_default(),
            touched: w.touched,
            written_at: w.at,
        })
        .collect())
}

/// A summary never clones journal text.
pub fn summaries_of(state: &State, bot: &ObjectId) -> Result<Vec<Summary>, SessionError> {
    ordered(state)
        .into_iter()
        .filter(|(_, row)| &row.started.bot == bot)
        .map(|(run, row)| summary_row(state, run, row))
        .collect()
}

fn summary_row(
    state: &State,
    run: &RunId,
    row: &super::state::Row,
) -> Result<Summary, SessionError> {
    let resets = crate::session::resets_of(&session_history(state, run)?, row.started.started_on);
    let set_back = resets
        .iter()
        .try_fold(0u64, |n, r| n.checked_add(r.total))
        .ok_or_else(|| SessionError::Unreadable {
            what: "served resets overflow".into(),
        })?;
    Ok(Summary {
        run: run.clone(),
        id: row.started.card.clone(),
        sid: public_name(state, run).map(str::to_string),
        bot: row.started.bot.clone(),
        focus: row.started.focus.clone(),
        started_at: row.started.started_at,
        started_on: row.started.started_on,
        state: row.state,
        entry_count: row.entries.len(),
        last_beat: last_beat_of(state, run, row),
        last_beat_on: beat_day(
            &row.entries,
            row.started.started_on,
            taken_on_of(state, run),
        ),
        stated_day: row.stated_day,
        served_chars: state.total(run).map_err(|e| SessionError::Unreadable {
            what: e.to_string(),
        })?,
        compactions: resets.len() as u64,
        served_set_back: set_back,
    })
}

/// The summary of the run a card or a public name names, whoever's it is. A card
/// identity takes precedence over an equal public run name, as in [`run_named`].
pub fn summary_named(state: &State, name: &str) -> Result<Option<Summary>, SessionError> {
    let run = state
        .cards
        .get(&SessionCardId(name.into()))
        .cloned()
        .unwrap_or_else(|| RunId(name.into()));
    state
        .runs
        .get(&run)
        .map(|row| summary_row(state, &run, row))
        .transpose()
}

/// How many runs each bot has.
pub fn run_counts(state: &State) -> BTreeMap<ObjectId, usize> {
    let mut counts = BTreeMap::new();
    for row in state.runs.values() {
        *counts.entry(row.started.bot.clone()).or_insert(0) += 1;
    }
    counts
}

/// What could not be read of a bot's imported runs.
pub fn unreadable_of<'a>(state: &'a State, bot: &ObjectId) -> Vec<&'a Unreadable> {
    state
        .unreadable
        .iter()
        .filter(|held| {
            state
                .runs
                .get(&held.run)
                .is_some_and(|row| &row.started.bot == bot)
        })
        .collect()
}

pub fn run_starts(state: &State, bot: Option<&ObjectId>) -> Vec<crate::session::RunStart> {
    ordered(state)
        .into_iter()
        .filter(|(_, row)| bot.is_none_or(|b| b == &row.started.bot))
        .map(|(run, row)| crate::session::RunStart {
            started_at: row.started.started_at,
            state: row.state,
            last_beat: last_beat_of(state, run, row),
            last_beat_on: beat_day(
                &row.entries,
                row.started.started_on,
                taken_on_of(state, run),
            ),
            stated_day: row.stated_day,
            readable: true,
        })
        .collect()
}

pub fn run_totals(state: &State) -> Result<Vec<Totals>, SessionError> {
    ordered(state)
        .into_iter()
        .map(|(run, row)| {
            let history = session_history(state, run)?;
            Ok(Totals {
                run: run.clone(),
                bot: row.started.bot.clone(),
                started_at: row.started.started_at,
                started_on: row.started.started_on,
                served_chars: state.total(run).map_err(|e| SessionError::Unreadable {
                    what: e.to_string(),
                })?,
                resets: crate::session::resets_of(&history, row.started.started_on),
                dated_from: history.iter().filter_map(|h| h.written_at).min(),
            })
        })
        .collect()
}

pub(super) fn fresh(state: &State, run: &RunId, now: Timestamp) -> bool {
    state.runs.contains_key(run)
        || state.keys.get(run).is_some_and(|k| {
            k.minted_at >= now.checked_sub(MINTED_NOTE_KEPT).unwrap_or(Timestamp::MIN)
        })
}

pub fn resolve_verifier<'a>(
    state: &'a State,
    verifier: &Verifier,
    now: Timestamp,
) -> Option<&'a RunId> {
    let run = state
        .verifiers
        .get(verifier)
        .filter(|run| fresh(state, run, now))?;
    (state.keys.get(run)?.verifier.as_ref() == Some(verifier)).then_some(run)
}

pub fn snapshot(state: &State, now: Timestamp) -> State {
    let mut out = state.clone();
    out.keys.retain(|run, _| fresh(state, run, now));
    out.verifiers.retain(|_, run| out.keys.contains_key(run));
    out
}

pub fn wrapped_by_agent(state: &State, agent: &str) -> Result<Option<Run>, SessionError> {
    let run = state
        .agents
        .get(agent)
        .into_iter()
        .flatten()
        .filter_map(|r| state.runs.get(r).map(|row| (r, row)))
        .filter(|(_, row)| row.state == SessionState::Wrapped)
        .max_by_key(|(_, row)| (row.wrapped_at, &row.started.card));
    run.map(|(r, _)| session(state, r)).transpose()
}

/// How a reader calls the run named `name`, whose record it has.
pub fn state_read(state: &State, name: &str, now: Timestamp) -> Option<SessionState> {
    let card = state.cards.get(&SessionCardId(name.into())).cloned();
    let run = card.unwrap_or_else(|| RunId(name.into()));
    state
        .runs
        .get(&run)
        .map(|row| read_state_of(state, &run, row, now))
}

pub fn reads_active(state: &State, name: &str, now: Timestamp) -> bool {
    state_read(state, name, now) == Some(SessionState::Active)
}

fn read_state_of(
    state: &State,
    run: &RunId,
    row: &super::state::Row,
    now: Timestamp,
) -> SessionState {
    crate::session::read_state(
        row.state,
        last_beat_of(state, run, row),
        beat_day(
            &row.entries,
            row.started.started_on,
            taken_on_of(state, run),
        ),
        row.stated_day,
        now,
    )
}

pub fn live_by_agent(
    state: &State,
    agent: &str,
    now: Timestamp,
) -> Result<Option<Run>, SessionError> {
    let run = state
        .agents
        .get(agent)
        .into_iter()
        .flatten()
        .filter_map(|r| state.runs.get(r).map(|row| (r, row)))
        .filter(|(r, row)| {
            read_state_of(state, r, row, now) == SessionState::Active
                && row.agent.as_deref() == Some(agent)
        })
        .max_by_key(|(_, row)| (row.started.started_at, &row.started.card));
    run.map(|(r, _)| session(state, r)).transpose()
}

pub fn charter_change(state: &State, bot: &ObjectId) -> Option<CharterNotice> {
    state.charters.get(bot).map(|(by, at)| CharterNotice {
        by: by.clone(),
        at: *at,
    })
}

pub fn unreadable_observations(state: &State) -> &[Unreadable] {
    &state.unreadable
}

pub fn call_counts(state: &State) -> Result<Vec<UsageCount>, SessionError> {
    let mut counts = BTreeMap::<UsageKey, u64>::new();
    for (key, n) in &state.usage {
        CallOutcome::from_tokens(
            &key.outcome,
            key.fix_by.as_deref().unwrap_or(""),
            key.code.as_deref().unwrap_or(""),
        )
        .ok_or_else(|| SessionError::Unreadable {
            what: "usage outcome".into(),
        })?;
        let mut grouped = key.clone();
        grouped.run = None;
        let total = counts.entry(grouped).or_default();
        *total = total
            .checked_add(*n)
            .ok_or_else(|| SessionError::Unreadable {
                what: "usage count overflow".into(),
            })?;
    }
    Ok(counts
        .into_iter()
        .map(|(key, count)| UsageCount { key, count })
        .collect())
}

pub fn run_calls(state: &State, run: &RunId) -> Result<Vec<RunCount>, SessionError> {
    let mut counts = BTreeMap::<(String, CallOutcome), u64>::new();
    for baseline in state.imported_run_usage.get(run).into_iter().flatten() {
        let outcome = CallOutcome::from_tokens(
            &baseline.outcome,
            baseline.fix_by.as_deref().unwrap_or(""),
            baseline.code.as_deref().unwrap_or(""),
        )
        .ok_or_else(|| SessionError::Unreadable {
            what: "imported run outcome".into(),
        })?;
        let count = counts.entry((baseline.verb.clone(), outcome)).or_default();
        *count = count
            .checked_add(baseline.calls)
            .ok_or_else(|| SessionError::Unreadable {
                what: "imported run count overflow".into(),
            })?;
    }

    for (key, n) in state
        .usage
        .iter()
        .filter(|(key, _)| key.run.as_ref() == Some(run))
    {
        let outcome = CallOutcome::from_tokens(
            &key.outcome,
            key.fix_by.as_deref().unwrap_or(""),
            key.code.as_deref().unwrap_or(""),
        )
        .ok_or_else(|| SessionError::Unreadable {
            what: "usage outcome".into(),
        })?;
        let total = counts.entry((key.verb.clone(), outcome)).or_default();
        *total = total
            .checked_add(*n)
            .ok_or_else(|| SessionError::Unreadable {
                what: "run count overflow".into(),
            })?;
    }
    Ok(counts
        .into_iter()
        .map(|((verb, outcome), count)| RunCount {
            run: run.clone(),
            verb,
            outcome,
            count,
        })
        .collect())
}

pub fn served_days(state: &State) -> Vec<ServedDay> {
    let mut days_by_run = state.imported_days.clone();
    for (run, days) in &state.served {
        for (day, chars) in days {
            let count = days_by_run
                .entry(run.clone())
                .or_default()
                .entry(*day)
                .or_default();
            *count = count
                .checked_add(*chars)
                .expect("apply checks each dated count");
        }
    }
    days_by_run
        .iter()
        .flat_map(|(run, days)| {
            days.iter()
                .filter(|(_, n)| **n != 0)
                .filter_map(|(day, chars)| {
                    let row = state.runs.get(run)?;
                    Some(ServedDay {
                        run: run.clone(),
                        card: row.started.card.clone(),
                        bot: row.started.bot.clone(),
                        day: *day,
                        chars: *chars,
                    })
                })
        })
        .collect()
}

/// Import sources keep independent ordinals when a bot changed its handle.
pub fn imported_charters<'a>(
    state: &'a State,
    bot: &ObjectId,
) -> impl Iterator<Item = &'a super::ImportedCharter> {
    state
        .imported_charters
        .get(bot)
        .into_iter()
        .flat_map(|sources| sources.values())
}

/// A legacy card can have no public name; the internal address still names its card.
pub fn public_name<'a>(state: &'a State, run: &RunId) -> Option<&'a str> {
    state
        .runs
        .get(run)?
        .stored_sid
        .as_deref()
        .filter(|name| crate::session::is_readable_sid(name))
}

/// **A run as its key or its name finds it**, whether or not it has written yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub run: RunId,
    /// What others call it, which opens nothing.
    pub name: String,
    pub bot: ObjectId,
    /// Its record, once it has written.
    pub card: Option<SessionCardId>,
    pub zone: Option<String>,
    pub day: Option<jiff::civil::Date>,
    /// When it was handed its charter: at its start, unless its log says another moment.
    pub charter_told: Timestamp,
}

fn held(state: &State, run: &RunId, now: Timestamp) -> Option<Held> {
    let Some(row) = state.runs.get(run) else {
        let key = state.keys.get(run).filter(|_| fresh(state, run, now))?;
        return Some(Held {
            run: run.clone(),
            name: run.0.clone(),
            bot: key.bot.clone(),
            card: None,
            zone: key.timezone.clone(),
            day: key.day,
            charter_told: key.charter_told.unwrap_or(key.minted_at),
        });
    };
    let card = row.started.card.clone();
    Some(Held {
        run: run.clone(),
        name: public_name(state, run).unwrap_or(&card.0).to_string(),
        bot: row.started.bot.clone(),
        card: Some(card),
        zone: row.started.timezone.clone(),
        day: row.stated_day.or(row.started.started_on),
        charter_told: row.charter_told.unwrap_or(row.started.started_at),
    })
}

/// The run `key` opens.
pub fn opened_by(state: &State, key: &str, now: Timestamp) -> Option<Held> {
    held(
        state,
        resolve_verifier(state, &Verifier::of(key), now)?,
        now,
    )
}

/// The run others call `name`.
pub fn held_named(state: &State, name: &str, now: Timestamp) -> Option<Held> {
    let card = state.cards.get(&SessionCardId(name.into())).cloned();
    held(state, &card.unwrap_or_else(|| RunId(name.into())), now)
}

/// The run `key` opened once, and how and when a key was last taken from it.
pub fn closed_to(state: &State, key: &str, now: Timestamp) -> Option<(Held, RetiredBy, Timestamp)> {
    let key = Verifier::of(key);
    let run = state.verifiers.get(&key)?;
    let has = state
        .keys
        .get(run)
        .filter(|has| has.verifier.as_ref() != Some(&key))?;
    let (_, by, at) = has.retired.as_ref()?;
    Some((held(state, run, now)?, *by, *at))
}

/// The wrapped run whose window the unspent `code` opens.
pub fn offered_to(state: &State, code: &str, now: Timestamp) -> Option<Held> {
    let offered =
        crate::session::is_wrap_code(code).then(|| Window::Offered(Verifier::of(code)))?;
    let (run, _) = state.runs.iter().find(|(_, row)| row.window == offered)?;
    held(state, run, now)
}

/// The runs of `bot` whose key still opens them and that no reader calls over, by name.
pub fn live_runs(state: &State, bot: &ObjectId, now: Timestamp) -> Vec<Held> {
    let open = |(run, key): (&RunId, &super::state::Key)| {
        let is_over = |row| read_state_of(state, run, row, now) != SessionState::Active;
        let live = key.verifier.is_some() && !state.runs.get(run).is_some_and(is_over);
        held(state, run, now).filter(|held| live && held.bot == *bot)
    };
    let mut live: Vec<Held> = state.keys.iter().filter_map(open).collect();
    live.sort_by(|a, b| a.name.cmp(&b.name));
    live
}
