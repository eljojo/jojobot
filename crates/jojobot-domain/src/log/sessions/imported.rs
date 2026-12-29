//! **Runs from before the log**, as the import put them down, and how they become the runs it holds.

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use super::state::add;
use super::{ApplyError, Entry, Run, Started, State, Unreadable, Verifier, Window};
use crate::session::history::{ChangeKind, SessionChange, Wording};
use crate::session::{JournalEntry, RetiredBy, SessionState};
use crate::usage::{CallOutcome, Reset};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedKey {
    pub verifier: Option<Verifier>,
    pub retired: Option<(Verifier, RetiredBy, Timestamp)>,
    pub taken_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedHistory {
    pub ordinal: u64,
    pub kind: Option<String>,
    pub value: Option<String>,
    pub at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedWording {
    pub ordinal: u64,
    pub text: String,
    pub touched: Option<Timestamp>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedEntry {
    pub ordinal: u64,
    pub entry: JournalEntry,
    pub wordings: Vec<ImportedWording>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Imported {
    pub started: Started,
    pub stored_sid: Option<String>,
    pub state: SessionState,
    pub agent: Option<String>,
    pub stated_day: Option<Date>,
    pub window: Window,
    pub charter_told: Option<Timestamp>,
    pub displaced_by: Option<crate::log::RunId>,
    pub key: Option<ImportedKey>,
    pub entries: Vec<ImportedEntry>,
    pub history: Vec<ImportedHistory>,
    pub unreadable: Vec<Unreadable>,
    /// Current total and dated lifetime counts are independent after a compaction.
    pub served_total: u64,
    pub served_days: Vec<(Date, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedRunUsage {
    pub run: crate::log::RunId,
    pub verb: String,
    pub outcome: String,
    pub fix_by: Option<String>,
    pub code: Option<String>,
    pub calls: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedCharterChange {
    pub ordinal: u64,
    pub by: crate::log::ObjectId,
    pub run: Option<crate::log::RunId>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportedCharter {
    pub source: String,
    pub bot: crate::log::ObjectId,
    pub current: Option<(crate::log::ObjectId, Timestamp)>,
    pub history: Vec<ImportedCharterChange>,
}

impl Imported {
    /// The run this was. Its changes keep their numbers, those that could not be read too.
    fn run(&self) -> Run {
        let read = self.history.iter().map(|change| SessionChange {
            ordinal: change.ordinal as usize,
            changed: change.kind.as_deref().and_then(ChangeKind::from_token),
            value: change.value.clone(),
            written_at: change.at,
        });
        let unread = self.unreadable.iter().map(unread);
        let mut changes: Vec<_> = read.chain(unread).collect();
        changes.sort_by_key(|change| change.ordinal);
        let (started, key) = (&self.started, self.key.as_ref());
        Run {
            card: started.card.clone(),
            wrote: true,
            focus: started.focus.clone(),
            started_on: started.started_on,
            timezone: started.timezone.clone(),
            stated_day: self.stated_day,
            charter_told: self.charter_told,
            key: key.and_then(|key| key.verifier.clone()),
            ended: key
                .and_then(|key| key.retired.as_ref())
                .map(|(_, by, at)| (*by, *at)),
            taken_at: key.and_then(|key| key.taken_at),
            state: self.state,
            displaced_by: self.displaced_by.clone(),
            window: self.window.clone(),
            agent: self.agent.clone(),
            entries: self.entries.iter().map(ImportedEntry::entry).collect(),
            resets: resets_of(&changes, started.started_on),
            changes,
            unreadable: self.unreadable.clone(),
            served: self.served_total,
            served_on: self.served_days.iter().copied().collect(),
            ..Run::new(started.run.clone(), started.bot.clone(), started.started_at)
        }
    }
}

/// A change that could not be read: its number and its moment, where one was kept.
fn unread(change: &Unreadable) -> SessionChange {
    SessionChange {
        ordinal: change.ordinal as usize,
        changed: None,
        value: None,
        written_at: change.at,
    }
}

impl Run {
    /// Keep a change that could not be read, at its own number, so that no later change takes it.
    pub(super) fn keep_unreadable(&mut self, held: &Unreadable) {
        let change = unread(held);
        let place = self
            .changes
            .partition_point(|kept| kept.ordinal <= change.ordinal);
        self.changes.insert(place, change);
        self.unreadable.push(held.clone());
    }
}

impl ImportedEntry {
    fn entry(&self) -> Entry {
        let as_worded = |wording: &ImportedWording| Wording {
            revision: wording.ordinal,
            text: wording.text.clone(),
            touched: wording.touched,
            written_at: wording.at,
        };
        // The newest wording is the entry itself. The old store kept the stamp of a rewrite on
        // both, and the later one stands.
        let mut said = self.entry.clone();
        let (newest, wording, before) = match self.wordings.split_last() {
            Some((newest, before)) => {
                said.touched = said.touched.max(newest.touched);
                (newest.at, newest.ordinal, before)
            }
            None => (self.entry.at, 1, &[][..]),
        };
        let worded = self.wordings.last().map(|newest| &newest.text);
        Entry {
            worded: worded.filter(|text| **text != said.text).cloned(),
            said,
            number: self.ordinal,
            wording,
            worded_at: newest,
            before: before.iter().map(as_worded).collect(),
        }
    }
}

/// **The compactions a run reported, oldest first**, each on the day the run was in: the day it
/// stated when it began, moved by each change of that day.
fn resets_of(changes: &[SessionChange], mut day: Option<Date>) -> Vec<Reset> {
    let mut resets = Vec::new();
    for change in changes {
        let value = change.value.as_deref();
        match change.changed {
            Some(ChangeKind::StatedDay) => day = value.and_then(|text| text.parse().ok()),
            Some(ChangeKind::ServedReset) => {
                let total = value.and_then(|text| text.parse().ok());
                resets.extend(total.zip(change.written_at).map(|(total, at)| Reset {
                    total,
                    at,
                    day,
                }));
            }
            _ => {}
        }
    }
    resets
}

#[cfg(test)]
mod reset_day_tests;

impl State {
    pub(super) fn import(&mut self, image: &Imported) -> Result<(), ApplyError> {
        let run = image.run();
        let keys = image.key.iter().flat_map(|key| {
            key.verifier
                .iter()
                .chain(key.retired.iter().map(|(old, ..)| old))
        });
        self.verifiers
            .extend(keys.map(|key| (key.clone(), run.run.clone())));
        if self.runs.contains_key(&run.run) {
            return Err(ApplyError::Held(run.run));
        }
        self.insert(run);
        Ok(())
    }

    pub(super) fn import_calls(&mut self, usage: &ImportedRunUsage) -> Result<(), ApplyError> {
        let word = |word: &Option<String>| word.clone().unwrap_or_default();
        let outcome =
            CallOutcome::from_tokens(&usage.outcome, &word(&usage.fix_by), &word(&usage.code));
        let outcome = outcome.ok_or_else(|| ApplyError::Outcome(usage.verb.clone()))?;
        // The counts of a run that is no longer there say nothing of any other.
        if let Some(run) = self.runs.get_mut(&usage.run) {
            add(
                run.calls.entry((usage.verb.clone(), outcome)).or_default(),
                usage.calls,
            );
        }
        Ok(())
    }

    pub(super) fn import_charter(&mut self, charter: &ImportedCharter) {
        let listed = charter.history.iter().map(|change| change.at).max();
        self.charter_listed_until = self.charter_listed_until.max(listed);
        let held = self.charters.get(&charter.bot);
        if let Some(current) = charter
            .current
            .as_ref()
            .filter(|new| held.is_none_or(|held| held.1 <= new.1))
        {
            self.charters.insert(charter.bot.clone(), current.clone());
        }
    }
}
