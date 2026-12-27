use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use super::{Change, SessionEvent, Started, Unreadable, UsageKey, Verifier, Window};
use crate::log::ObjectId;
use crate::log::shared_map::SharedMap;
use crate::log::{RunId, SessionCardId};
use crate::session::{EntryId, JournalEntry, RetiredBy, SessionState};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    #[error("the event names an unknown run: {0:?}")]
    UnknownRun(RunId),
    #[error("the event repeats an identity already held")]
    IdentityHeld,
    #[error("the event names an unknown journal entry")]
    UnknownEntry,
    #[error("the event has an invalid stored ordinal")]
    Ordinal,
    #[error("the event exceeds a counter's range")]
    Overflow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(super) struct Key {
    pub bot: ObjectId,
    pub verifier: Option<Verifier>,
    pub minted_at: Timestamp,
    pub retired: Option<(Verifier, RetiredBy, Timestamp)>,
    pub taken_at: Option<Timestamp>,
    #[serde(default)]
    pub taken_on: Option<Date>,
    pub timezone: Option<String>,
    pub day: Option<Date>,
    /// When a run that has not written yet was handed its charter.
    #[serde(default)]
    pub charter_told: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(super) struct History {
    pub ordinal: u64,
    pub kind: Option<String>,
    pub value: Option<String>,
    pub at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(super) struct Wording {
    pub ordinal: u64,
    /// None on the newest wording, whose text is the entry's own.
    pub text: Option<String>,
    pub touched: Option<Timestamp>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(super) struct Row {
    pub started: Started,
    pub stored_sid: Option<String>,
    pub state: SessionState,
    pub agent: Option<String>,
    pub hosts: BTreeSet<String>,
    pub stated_day: Option<Date>,
    pub window: Window,
    pub wrapped_at: Option<Timestamp>,
    pub wraps: u64,
    pub charter_told: Option<Timestamp>,
    pub displaced_by: Option<RunId>,
    pub entries: Vec<JournalEntry>,
    pub entry_ordinals: BTreeMap<EntryId, u64>,
    pub wordings: BTreeMap<EntryId, Vec<Wording>>,
    pub history: Vec<History>,
}

/// Runtime facts only. The family is not a member of projection::State in S1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct State {
    pub(super) runs: SharedMap<RunId, Row>,
    pub(super) cards: SharedMap<SessionCardId, RunId>,
    pub(super) keys: SharedMap<RunId, Key>,
    /// Every key a run ever had. The one its row names opens it, and the others are told why not.
    pub(super) verifiers: SharedMap<Verifier, RunId>,
    pub(super) agents: SharedMap<String, BTreeSet<RunId>>,
    pub(super) charters: SharedMap<ObjectId, (ObjectId, Timestamp)>,
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<(UsageKey, u64)>")]
    pub(super) usage: SharedMap<UsageKey, u64>,
    pub(super) served: SharedMap<RunId, BTreeMap<Date, u64>>,
    pub(super) baselines: SharedMap<RunId, u64>,
    pub(super) imported_days: SharedMap<RunId, BTreeMap<Date, u64>>,
    pub(super) imported_run_usage: SharedMap<RunId, Vec<super::ImportedRunUsage>>,
    pub(super) imported_charters: SharedMap<ObjectId, BTreeMap<String, super::ImportedCharter>>,
    pub(super) resets: SharedMap<RunId, Vec<(u64, Timestamp)>>,
    pub(super) unreadable: Vec<Unreadable>,
    /// Replaced from the durable heartbeat home at boot, never emitted as an event.
    pub(super) leases: SharedMap<ObjectId, (RunId, Timestamp)>,
    pub(super) imported: bool,
}

impl State {
    /// Run activity advances a stated clock; the heartbeat lease overlay does not.
    pub fn newest_stamp_from(&self, day: Date) -> Option<Timestamp> {
        self.runs
            .values()
            .flat_map(|row| {
                [Some(row.started.started_at), row.charter_told]
                    .into_iter()
                    .flatten()
                    .chain(row.history.iter().filter_map(|entry| entry.at))
                    .chain(
                        row.entries.iter().flat_map(|entry| {
                            [Some(entry.at), entry.touched].into_iter().flatten()
                        }),
                    )
                    .chain(row.wordings.values().flatten().flat_map(|wording| {
                        [Some(wording.at), wording.touched].into_iter().flatten()
                    }))
            })
            .chain(self.keys.values().flat_map(|key| {
                [
                    Some(key.minted_at),
                    key.taken_at,
                    key.retired.as_ref().map(|(_, _, at)| *at),
                ]
                .into_iter()
                .flatten()
            }))
            .chain(self.charters.values().map(|(_, at)| *at))
            .chain(
                self.imported_charters
                    .values()
                    .flat_map(|sources| sources.values())
                    .flat_map(|charter| {
                        charter
                            .current
                            .iter()
                            .map(|(_, at)| *at)
                            .chain(charter.history.iter().map(|change| change.at))
                    }),
            )
            .chain(self.unreadable.iter().filter_map(|row| row.at))
            .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day)
            .max()
    }

    pub fn import_completed(&self) -> bool {
        self.imported
    }

    pub fn replay<'a>(
        events: impl IntoIterator<Item = &'a SessionEvent>,
    ) -> Result<Self, ApplyError> {
        let mut state = Self::default();
        for event in events {
            state.apply(event)?;
        }
        Ok(state)
    }

    pub(super) fn row(&self, run: &RunId) -> Result<&Row, ApplyError> {
        self.runs
            .get(run)
            .ok_or_else(|| ApplyError::UnknownRun(run.clone()))
    }

    pub(super) fn total(&self, run: &RunId) -> Result<u64, ApplyError> {
        let total = self
            .served
            .get(run)
            .into_iter()
            .flat_map(|days| days.values())
            .try_fold(
                u128::from(self.baselines.get(run).copied().unwrap_or(0)),
                |n, x| n.checked_add(u128::from(*x)),
            )
            .ok_or(ApplyError::Overflow)?;
        let remaining = self
            .resets
            .get(run)
            .into_iter()
            .flatten()
            .try_fold(total, |n, (x, _)| n.checked_sub(u128::from(*x)))
            .ok_or(ApplyError::Overflow)?;
        u64::try_from(remaining).map_err(|_| ApplyError::Overflow)
    }

    pub(super) fn day_total(&self, run: &RunId, day: &Date) -> Result<u64, ApplyError> {
        self.served
            .get(run)
            .and_then(|days| days.get(day))
            .copied()
            .unwrap_or(0)
            .checked_add(
                self.imported_days
                    .get(run)
                    .and_then(|days| days.get(day))
                    .copied()
                    .unwrap_or(0),
            )
            .ok_or(ApplyError::Overflow)
    }

    fn record(&mut self, run: &RunId, kind: &str, value: Option<String>, at: Timestamp) {
        let imported = self
            .unreadable
            .iter()
            .filter(|row| &row.run == run)
            .map(|row| row.ordinal)
            .max()
            .unwrap_or(0);
        if let Some(row) = self.runs.get_mut(run) {
            let ordinal = row.history.last().map_or(0, |h| h.ordinal).max(imported) + 1;
            row.history.push(History {
                ordinal,
                kind: Some(kind.into()),
                value,
                at: Some(at),
            });
        }
    }

    /// Structural checks only, at a replay and at the admission of a batch alike. Policy
    /// belongs to prepare.
    pub fn apply(&mut self, event: &SessionEvent) -> Result<(), ApplyError> {
        match event {
            SessionEvent::SessionKeyIssued {
                run,
                bot,
                verifier,
                minted_at,
            } => {
                if self.verifiers.contains_key(verifier)
                    || self
                        .keys
                        .get(run)
                        .is_some_and(|key| key.verifier.is_some() || key.bot != *bot)
                {
                    return Err(ApplyError::IdentityHeld);
                }
                if let Some(key) = self.keys.get_mut(run) {
                    key.verifier = Some(verifier.clone());
                    key.taken_at = Some(*minted_at);
                } else {
                    self.keys.insert(
                        run.clone(),
                        Key {
                            bot: bot.clone(),
                            verifier: Some(verifier.clone()),
                            minted_at: *minted_at,
                            retired: None,
                            // A key minted for a run that already exists is a pick-up; the first key
                            // of a run that starts with it is not a beat of its own.
                            taken_at: self.runs.contains_key(run).then_some(*minted_at),
                            taken_on: None,
                            timezone: None,
                            day: None,
                            charter_told: None,
                        },
                    );
                }
                self.verifiers.insert(verifier.clone(), run.clone());
                self.record(run, "key", None, *minted_at);
            }
            SessionEvent::SessionKeyRetired {
                run,
                verifier,
                by,
                at,
                replaced_by,
            } => {
                let key = self
                    .keys
                    .get(run)
                    .ok_or_else(|| ApplyError::UnknownRun(run.clone()))?;
                if key.verifier.as_ref() != Some(verifier)
                    || replaced_by
                        .as_ref()
                        .is_some_and(|v| self.verifiers.contains_key(v))
                {
                    return Err(ApplyError::IdentityHeld);
                }
                if let Some(next) = replaced_by {
                    self.verifiers.insert(next.clone(), run.clone());
                }
                let key = self.keys.get_mut(run).expect("held above");
                key.verifier = replaced_by.clone();
                key.retired = Some((verifier.clone(), *by, *at));
                if *by == RetiredBy::Resumed {
                    key.taken_at = Some(*at);
                }
                if let Some(row) = self.runs.get_mut(run) {
                    row.displaced_by = None;
                }
                self.record(run, "key", None, *at);
            }
            SessionEvent::SessionStarted(started) => {
                if self.runs.contains_key(&started.run) || self.cards.contains_key(&started.card) {
                    return Err(ApplyError::IdentityHeld);
                }
                self.cards.insert(started.card.clone(), started.run.clone());
                self.runs.insert(
                    started.run.clone(),
                    Row {
                        started: started.clone(),
                        stored_sid: Some(started.run.0.clone()),
                        state: SessionState::Active,
                        agent: None,
                        hosts: BTreeSet::new(),
                        stated_day: None,
                        window: Window::Closed,
                        wrapped_at: None,
                        wraps: 0,
                        charter_told: None,
                        displaced_by: None,
                        entries: Vec::new(),
                        entry_ordinals: BTreeMap::new(),
                        wordings: BTreeMap::new(),
                        history: Vec::new(),
                    },
                );
                self.record(
                    &started.run,
                    "begin",
                    Some(started.focus.clone()),
                    started.started_at,
                );
            }
            SessionEvent::SessionChanged { run, change, at } => self.change(run, change, *at)?,
            SessionEvent::JournalEntryWritten {
                run,
                entry,
                ordinal,
                at,
                on,
                text,
                beat,
                closing,
                closing_focus,
            } => {
                let row = self.row(run)?;
                if *ordinal != row.entry_ordinals.values().copied().max().unwrap_or(0) + 1
                    || row.wordings.contains_key(entry)
                {
                    return Err(ApplyError::Ordinal);
                }
                let row = self.runs.get_mut(run).expect("held above");
                row.entry_ordinals.insert(entry.clone(), *ordinal);
                row.entries.push(JournalEntry {
                    id: entry.clone(),
                    at: *at,
                    on: *on,
                    text: text.clone(),
                    touched: None,
                    beat: beat.clone(),
                    closing: *closing,
                    closing_focus: closing_focus.clone(),
                });
                row.wordings.insert(
                    entry.clone(),
                    vec![Wording {
                        ordinal: 1,
                        text: None,
                        touched: None,
                        at: *at,
                    }],
                );
                self.record(run, "entry", Some(entry.to_string()), *at);
            }
            SessionEvent::JournalEntryRevised {
                run,
                entry,
                wording_ordinal,
                text,
                touched,
                at,
            } => {
                let row = self.row(run)?;
                let prior = row.wordings.get(entry).ok_or(ApplyError::UnknownEntry)?;
                if *wording_ordinal != prior.last().map_or(1, |w| w.ordinal + 1) {
                    return Err(ApplyError::Ordinal);
                }
                let row = self.runs.get_mut(run).expect("held above");
                let held = row
                    .entries
                    .iter_mut()
                    .find(|e| &e.id == entry)
                    .ok_or(ApplyError::UnknownEntry)?;
                let kind = if held.beat.is_some() {
                    "amend_beat"
                } else {
                    "amend_last"
                };
                let before = std::mem::replace(&mut held.text, text.clone());
                held.touched = *touched;
                let wordings = row.wordings.get_mut(entry).expect("held above");
                // The wording being replaced takes the text the entry held until now.
                if let Some(previous) = wordings.last_mut() {
                    previous.text.get_or_insert(before);
                }
                wordings.push(Wording {
                    ordinal: *wording_ordinal,
                    text: None,
                    touched: *touched,
                    at: *at,
                });
                self.record(run, kind, Some(entry.to_string()), *at);
            }
            SessionEvent::CharterChangeNoted { bot, by, at } => {
                self.charters.insert(bot.clone(), (by.clone(), *at));
            }
            SessionEvent::UsageCounted { key, increments } => {
                let next = self
                    .usage
                    .get(key)
                    .copied()
                    .unwrap_or(0)
                    .checked_add(*increments)
                    .ok_or(ApplyError::Overflow)?;
                self.usage.insert(key.clone(), next);
            }
            SessionEvent::ServedCounted { run, day, chars } => {
                self.row(run)?;
                self.day_total(run, day)?
                    .checked_add(*chars)
                    .ok_or(ApplyError::Overflow)?;
                let next = self
                    .served
                    .get(run)
                    .and_then(|d| d.get(day))
                    .copied()
                    .unwrap_or(0)
                    .checked_add(*chars)
                    .ok_or(ApplyError::Overflow)?;
                self.total(run)?
                    .checked_add(*chars)
                    .ok_or(ApplyError::Overflow)?;
                self.served
                    .entry(run.clone())
                    .or_default()
                    .insert(*day, next);
            }
            SessionEvent::ServedReset {
                run,
                previous_total,
                at,
            } => {
                self.row(run)?;
                self.total(run)?
                    .checked_sub(*previous_total)
                    .ok_or(ApplyError::Overflow)?;
                self.resets
                    .entry(run.clone())
                    .or_default()
                    .push((*previous_total, *at));
                self.record(run, "served_reset", Some(previous_total.to_string()), *at);
            }
            SessionEvent::ServedBaselineImported { run, chars } => {
                self.row(run)?;
                if self.baselines.contains_key(run) {
                    return Err(ApplyError::IdentityHeld);
                }
                self.total(run)?
                    .checked_add(*chars)
                    .ok_or(ApplyError::Overflow)?;
                self.baselines.insert(run.clone(), *chars);
            }
            SessionEvent::UnreadableSessionImported(observed) => {
                self.unreadable.push(observed.clone());
            }
            SessionEvent::SessionImported(image) => super::imported::apply_imported(self, image)?,
            SessionEvent::RunUsageImported(usage) => super::imported::apply_run_usage(self, usage)?,
            SessionEvent::CharterImported(charter) => {
                super::imported::apply_charter(self, charter)?
            }
            SessionEvent::SessionsImportCompleted => {
                self.imported = true;
            }
        }
        Ok(())
    }

    fn change(&mut self, run: &RunId, change: &Change, at: Timestamp) -> Result<(), ApplyError> {
        // An issued key already names a run, even before its first write creates a card.
        if !self.runs.contains_key(run) {
            let key = self
                .keys
                .get_mut(run)
                .ok_or_else(|| ApplyError::UnknownRun(run.clone()))?;
            match change {
                Change::Timezone(zone) => key.timezone = zone.clone(),
                Change::StatedDay(day) => key.day = *day,
                Change::CharterTold(told) => key.charter_told = Some(*told),
                Change::TakenOn(_) => {}
                _ => return Err(ApplyError::UnknownRun(run.clone())),
            }
            return Ok(());
        }
        let row = self.runs.get_mut(run).expect("held above");
        let (kind, value) = match change {
            Change::TakenOn(day) => {
                if let Some(key) = self.keys.get_mut(run) {
                    key.taken_on = Some(*day);
                }
                return Ok(());
            }
            Change::Focus(focus) => {
                row.started.focus = focus.clone();
                ("focus", Some(focus.clone()))
            }
            Change::Timezone(zone) => {
                row.started.timezone = zone.clone();
                ("timezone", zone.clone())
            }
            Change::StatedDay(day) => {
                row.stated_day = *day;
                ("stated_day", day.map(|d| d.to_string()))
            }
            Change::Agent(agent) => {
                row.agent = Some(agent.clone());
                row.hosts.insert(agent.clone());
                self.agents
                    .entry(agent.clone())
                    .or_default()
                    .insert(run.clone());
                ("agent", Some(agent.clone()))
            }
            Change::WrapWindow(window) => {
                row.window = window.clone();
                (
                    "wrap_window",
                    match window {
                        Window::Offered(_) => Some("offered".into()),
                        Window::Open(_) => Some("open".into()),
                        Window::Closed => None,
                    },
                )
            }
            Change::CharterTold(told) => {
                row.charter_told = Some(*told);
                ("charter_told", Some(told.to_string()))
            }
            Change::State {
                state,
                displaced_by,
                ..
            } => {
                row.state = *state;
                row.displaced_by = displaced_by.clone();
                if *state == SessionState::Wrapped {
                    row.wrapped_at = Some(at);
                    row.wraps += 1;
                }
                if state.is_terminal() {
                    row.window = Window::Closed;
                }
                ("state", Some(state.as_token().into()))
            }
        };
        self.record(run, kind, value, at);
        Ok(())
    }
}
