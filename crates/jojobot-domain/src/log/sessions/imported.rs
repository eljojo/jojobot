//! Decided legacy images retain the values the row store could actually hold.

use super::*;
use crate::session::{JournalEntry, RetiredBy, SessionState};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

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

fn ordinals(values: impl IntoIterator<Item = u64>) -> Result<(), ApplyError> {
    let mut last = 0;
    for value in values {
        if value <= last || value == u64::MAX {
            return Err(ApplyError::Ordinal);
        }
        last = value;
    }
    Ok(())
}

/// **What an imported run must hold whatever the State holds**: ordinals that only rise, one
/// wording of an entry per ordinal, no history ordinal twice, unreadable rows of its own run and
/// one count a day. Admission and apply refuse the same images by asking this.
pub(super) fn image_is_whole(image: &Imported) -> Result<(), ApplyError> {
    use std::collections::{BTreeMap, BTreeSet};
    let run = &image.started.run;
    ordinals(image.entries.iter().map(|entry| entry.ordinal))?;
    ordinals(image.history.iter().map(|history| history.ordinal))?;
    ordinals(image.unreadable.iter().map(|history| history.ordinal))?;
    let mut ids = BTreeSet::new();
    for item in &image.entries {
        if !ids.insert(&item.entry.id) {
            return Err(ApplyError::IdentityHeld);
        }
        ordinals(item.wordings.iter().map(|wording| wording.ordinal))?;
    }
    let mut all_history = BTreeSet::new();
    for ordinal in image
        .history
        .iter()
        .map(|h| h.ordinal)
        .chain(image.unreadable.iter().map(|h| h.ordinal))
    {
        if !all_history.insert(ordinal) {
            return Err(ApplyError::Ordinal);
        }
    }
    if image.unreadable.iter().any(|h| &h.run != run) {
        return Err(ApplyError::UnknownRun(run.clone()));
    }
    let mut days = BTreeMap::new();
    for (day, chars) in &image.served_days {
        if days.insert(*day, *chars).is_some() {
            return Err(ApplyError::Ordinal);
        }
    }
    Ok(())
}

/// **Whether a run's imported usage would apply**: an outcome a call makes, before the import
/// completes, once per run, verb and outcome, and within the range of the run's count.
pub(super) fn usage_admits(state: &State, usage: &ImportedRunUsage) -> Result<(), ApplyError> {
    let outcome = crate::usage::CallOutcome::from_tokens(
        &usage.outcome,
        usage.fix_by.as_deref().unwrap_or(""),
        usage.code.as_deref().unwrap_or(""),
    )
    .ok_or(ApplyError::Ordinal)?;
    if state.import_completed()
        || state
            .imported_run_usage
            .get(&usage.run)
            .into_iter()
            .flatten()
            .any(|held| same_usage(held, usage))
    {
        return Err(ApplyError::IdentityHeld);
    }
    for held in super::run_calls(state, &usage.run).map_err(|_| ApplyError::Overflow)? {
        if held.verb == usage.verb && held.outcome == outcome {
            held.count
                .checked_add(usage.calls)
                .ok_or(ApplyError::Overflow)?;
        }
    }
    Ok(())
}

/// One run's usage of one verb with one outcome.
pub(super) fn same_usage(held: &ImportedRunUsage, usage: &ImportedRunUsage) -> bool {
    held.run == usage.run
        && held.verb == usage.verb
        && held.outcome == usage.outcome
        && held.fix_by == usage.fix_by
        && held.code == usage.code
}

/// **Whether an imported charter would apply**: before the import completes, once per bot and
/// source, with its history's ordinals rising.
pub(super) fn charter_admits(state: &State, charter: &ImportedCharter) -> Result<(), ApplyError> {
    if state.import_completed()
        || state
            .imported_charters
            .get(&charter.bot)
            .is_some_and(|sources| sources.contains_key(&charter.source))
    {
        return Err(ApplyError::IdentityHeld);
    }
    ordinals(charter.history.iter().map(|h| h.ordinal))
}

pub(super) fn apply_imported(state: &mut State, image: &Imported) -> Result<(), ApplyError> {
    use super::state::{History, Key, Row, Wording};
    use std::collections::{BTreeMap, BTreeSet};
    let run = &image.started.run;
    if state.import_completed()
        || state.runs.contains_key(run)
        || state.cards.contains_key(&image.started.card)
        || state.keys.contains_key(run)
    {
        return Err(ApplyError::IdentityHeld);
    }
    if let Some(verifier) = image.key.as_ref().and_then(|key| key.verifier.as_ref())
        && state.verifiers.contains_key(verifier)
    {
        return Err(ApplyError::IdentityHeld);
    }
    image_is_whole(image)?;
    let mut entries = Vec::new();
    let mut entry_ordinals = BTreeMap::new();
    let mut wordings = BTreeMap::new();
    for item in &image.entries {
        if entry_ordinals
            .insert(item.entry.id.clone(), item.ordinal)
            .is_some()
        {
            return Err(ApplyError::IdentityHeld);
        }
        ordinals(item.wordings.iter().map(|wording| wording.ordinal))?;
        entries.push(item.entry.clone());
        wordings.insert(
            item.entry.id.clone(),
            item.wordings
                .iter()
                .enumerate()
                .map(|(at, wording)| Wording {
                    ordinal: wording.ordinal,
                    // The newest wording is held by the entry, unless the old rows disagree.
                    text: (at + 1 < item.wordings.len() || wording.text != item.entry.text)
                        .then(|| wording.text.clone()),
                    touched: wording.touched,
                    at: wording.at,
                })
                .collect(),
        );
    }
    let mut all_history = BTreeSet::new();
    for ordinal in image
        .history
        .iter()
        .map(|h| h.ordinal)
        .chain(image.unreadable.iter().map(|h| h.ordinal))
    {
        if !all_history.insert(ordinal) {
            return Err(ApplyError::Ordinal);
        }
    }
    if image.unreadable.iter().any(|h| &h.run != run) {
        return Err(ApplyError::UnknownRun(run.clone()));
    }
    let mut days = BTreeMap::new();
    for (day, chars) in &image.served_days {
        if days.insert(*day, *chars).is_some() {
            return Err(ApplyError::Ordinal);
        }
    }
    let hosts: BTreeSet<_> = image
        .history
        .iter()
        .filter(|h| h.kind.as_deref() == Some("agent"))
        .filter_map(|h| h.value.clone())
        .chain(image.agent.clone())
        .collect();
    let closing = image
        .entries
        .iter()
        .rev()
        .find(|entry| entry.entry.closing)
        .or_else(|| {
            image
                .entries
                .iter()
                .rev()
                .find(|entry| entry.entry.closing_focus.is_some())
        });
    let wrapped_at = Some(closing.map_or_else(
        || {
            crate::session::history::last_beat(
                image.started.started_at,
                image
                    .entries
                    .iter()
                    .map(|entry| (entry.entry.at, entry.entry.touched)),
            )
        },
        |entry| entry.entry.at,
    ));
    let wraps = image
        .history
        .iter()
        .filter(|h| h.kind.as_deref() == Some("state") && h.value.as_deref() == Some("wrapped"))
        .count() as u64;
    let row = Row {
        started: image.started.clone(),
        stored_sid: image.stored_sid.clone(),
        state: image.state,
        agent: image.agent.clone(),
        hosts: hosts.clone(),
        stated_day: image.stated_day,
        window: image.window.clone(),
        wrapped_at,
        wraps: wraps.max(u64::from(image.state == SessionState::Wrapped)),
        charter_told: image.charter_told,
        displaced_by: image.displaced_by.clone(),
        entries,
        entry_ordinals,
        wordings,
        history: image
            .history
            .iter()
            .map(|h| History {
                ordinal: h.ordinal,
                kind: h.kind.clone(),
                value: h.value.clone(),
                at: h.at,
            })
            .collect(),
    };
    if let Some(key) = &image.key {
        if let Some(verifier) = &key.verifier {
            state.verifiers.insert(verifier.clone(), run.clone());
        }
        state.keys.insert(
            run.clone(),
            Key {
                bot: image.started.bot.clone(),
                verifier: key.verifier.clone(),
                minted_at: image.started.started_at,
                retired: key.retired.clone(),
                taken_at: key.taken_at,
                timezone: image.started.timezone.clone(),
                day: image.stated_day.or(image.started.started_on),
            },
        );
    }
    for agent in hosts {
        state.agents.entry(agent).or_default().insert(run.clone());
    }
    state.cards.insert(image.started.card.clone(), run.clone());
    state.runs.insert(run.clone(), row);
    state.baselines.insert(run.clone(), image.served_total);
    state.imported_days.insert(run.clone(), days);
    state.unreadable.extend(image.unreadable.iter().cloned());
    Ok(())
}

pub(super) fn apply_run_usage(
    state: &mut State,
    usage: &ImportedRunUsage,
) -> Result<(), ApplyError> {
    usage_admits(state, usage)?;
    state
        .imported_run_usage
        .entry(usage.run.clone())
        .or_default()
        .push(usage.clone());
    Ok(())
}

pub(super) fn apply_charter(
    state: &mut State,
    charter: &ImportedCharter,
) -> Result<(), ApplyError> {
    charter_admits(state, charter)?;
    if let Some(current) = &charter.current
        && state
            .charters
            .get(&charter.bot)
            .is_none_or(|held| held.1 <= current.1)
    {
        state.charters.insert(charter.bot.clone(), current.clone());
    }
    state
        .imported_charters
        .entry(charter.bot.clone())
        .or_default()
        .insert(charter.source.clone(), charter.clone());
    Ok(())
}
