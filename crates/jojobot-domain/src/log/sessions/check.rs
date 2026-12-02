//! **Admission of a batch of session events**: what [`State::apply`] would refuse, asked of
//! the State and the events before the batch is sealed. It borrows the State and keeps only
//! what the batch itself changes. Of the imported events only a whole run is checked: the others
//! are the boot's, written before the import completes, and apply never refuses them.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::{ApplyError, Change, SessionEvent, State, UsageKey, Verifier};
use crate::log::RunId;
use crate::session::EntryId;

#[derive(Default)]
struct Check<'a> {
    runs: BTreeSet<&'a RunId>,
    cards: BTreeSet<&'a crate::log::SessionCardId>,
    keys: BTreeMap<&'a RunId, Option<&'a Verifier>>,
    verifiers: BTreeMap<&'a Verifier, bool>,
    entries: BTreeMap<&'a RunId, u64>,
    wordings: BTreeMap<(&'a RunId, &'a EntryId), u64>,
    usage: BTreeMap<&'a UsageKey, u64>,
    served: BTreeMap<(&'a RunId, Date), u64>,
    served_total: BTreeMap<&'a RunId, i128>,
    baselines: BTreeSet<&'a RunId>,
}

impl State {
    /// Refuse a batch whose events [`State::apply`] would refuse, without copying the State.
    pub fn check<'a>(
        &'a self,
        events: impl IntoIterator<Item = &'a SessionEvent>,
    ) -> Result<(), ApplyError> {
        let mut check = Check::default();
        events
            .into_iter()
            .try_for_each(|event| check.event(self, event))
    }
}

impl<'a> Check<'a> {
    fn known(&self, base: &State, run: &RunId) -> bool {
        self.runs.contains(run) || base.runs.contains_key(run)
    }

    fn require(&self, base: &State, run: &RunId) -> Result<(), ApplyError> {
        self.known(base, run)
            .then_some(())
            .ok_or_else(|| ApplyError::UnknownRun(run.clone()))
    }

    fn held(&self, base: &State, verifier: &Verifier) -> bool {
        self.verifiers
            .get(verifier)
            .copied()
            .unwrap_or_else(|| base.verifiers.contains_key(verifier))
    }

    fn key(&self, base: &'a State, run: &RunId) -> Option<Option<&'a Verifier>> {
        self.keys
            .get(run)
            .copied()
            .or_else(|| base.keys.get(run).map(|key| key.verifier.as_ref()))
    }

    fn event(&mut self, base: &'a State, event: &'a SessionEvent) -> Result<(), ApplyError> {
        match event {
            SessionEvent::SessionKeyIssued {
                run, bot, verifier, ..
            } => {
                let bot_differs = base.keys.get(run).is_some_and(|key| key.bot != *bot);
                if self.held(base, verifier)
                    || bot_differs
                    || self.key(base, run).flatten().is_some()
                {
                    return Err(ApplyError::IdentityHeld);
                }
                self.keys.insert(run, Some(verifier));
                self.verifiers.insert(verifier, true);
            }
            SessionEvent::SessionKeyRetired {
                run,
                verifier,
                replaced_by,
                ..
            } => {
                let held = self
                    .key(base, run)
                    .ok_or_else(|| ApplyError::UnknownRun(run.clone()))?;
                if held != Some(verifier)
                    || replaced_by
                        .as_ref()
                        .is_some_and(|next| self.held(base, next))
                {
                    return Err(ApplyError::IdentityHeld);
                }
                self.verifiers.insert(verifier, false);
                if let Some(next) = replaced_by {
                    self.verifiers.insert(next, true);
                }
                self.keys.insert(run, replaced_by.as_ref());
            }
            SessionEvent::SessionStarted(started) => {
                let card_held =
                    self.cards.contains(&started.card) || base.cards.contains_key(&started.card);
                if self.known(base, &started.run) || card_held {
                    return Err(ApplyError::IdentityHeld);
                }
                self.runs.insert(&started.run);
                self.cards.insert(&started.card);
            }
            SessionEvent::SessionChanged { run, change, .. } => {
                // An issued key names a run before its first write makes a card; only a
                // timezone or a stated day may land on it.
                let keyed = self.key(base, run).is_some()
                    && matches!(change, Change::Timezone(_) | Change::StatedDay(_));
                if !keyed {
                    self.require(base, run)?;
                }
            }
            SessionEvent::JournalEntryWritten {
                run,
                entry,
                ordinal,
                ..
            } => {
                self.require(base, run)?;
                let last = self.entries.get(run).copied().unwrap_or_else(|| {
                    base.runs.get(run).map_or(0, |row| {
                        row.entry_ordinals.values().copied().max().unwrap_or(0)
                    })
                });
                let held = self.wordings.contains_key(&(run, entry))
                    || base
                        .runs
                        .get(run)
                        .is_some_and(|row| row.wordings.contains_key(entry));
                if *ordinal != last + 1 || held {
                    return Err(ApplyError::Ordinal);
                }
                self.entries.insert(run, *ordinal);
                self.wordings.insert((run, entry), 1);
            }
            SessionEvent::JournalEntryRevised {
                run,
                entry,
                wording_ordinal,
                ..
            } => {
                self.require(base, run)?;
                let last = self.wordings.get(&(run, entry)).copied().or_else(|| {
                    base.runs
                        .get(run)?
                        .wordings
                        .get(entry)
                        .map(|held| held.last().map_or(1, |w| w.ordinal))
                });
                let last = last.ok_or(ApplyError::UnknownEntry)?;
                if *wording_ordinal != last + 1 {
                    return Err(ApplyError::Ordinal);
                }
                self.wordings.insert((run, entry), *wording_ordinal);
            }
            SessionEvent::UsageCounted { key, increments } => {
                let held = self
                    .usage
                    .get(key)
                    .copied()
                    .unwrap_or_else(|| base.usage.get(key).copied().unwrap_or(0));
                let next = held.checked_add(*increments).ok_or(ApplyError::Overflow)?;
                self.usage.insert(key, next);
            }
            SessionEvent::ServedCounted { run, day, chars } => {
                self.require(base, run)?;
                let held = match self.served.get(&(run, *day)) {
                    Some(held) => *held,
                    None => base.day_total(run, day)?,
                };
                let next = held.checked_add(*chars).ok_or(ApplyError::Overflow)?;
                let total = self.total(base, run)?;
                total
                    .checked_add(i128::from(*chars))
                    .filter(|sum| u64::try_from(*sum).is_ok())
                    .ok_or(ApplyError::Overflow)?;
                self.served.insert((run, *day), next);
                self.served_total.insert(run, total + i128::from(*chars));
            }
            SessionEvent::ServedReset {
                run,
                previous_total,
                ..
            } => {
                self.require(base, run)?;
                let total = self.total(base, run)?;
                if total < i128::from(*previous_total) {
                    return Err(ApplyError::Overflow);
                }
                self.served_total
                    .insert(run, total - i128::from(*previous_total));
            }
            SessionEvent::ServedBaselineImported { run, chars } => {
                self.require(base, run)?;
                if self.baselines.contains(run) || base.baselines.contains_key(run) {
                    return Err(ApplyError::IdentityHeld);
                }
                let total = self.total(base, run)?;
                total
                    .checked_add(i128::from(*chars))
                    .filter(|sum| u64::try_from(*sum).is_ok())
                    .ok_or(ApplyError::Overflow)?;
                self.baselines.insert(run);
                self.served_total.insert(run, total + i128::from(*chars));
            }
            // An imported run is the boot's, before the import completes: after it, or over a
            // run or card already held, apply refuses it, so admission does.
            SessionEvent::SessionImported(image) => {
                let card_held = self.cards.contains(&image.started.card)
                    || base.cards.contains_key(&image.started.card);
                if base.imported || self.known(base, &image.started.run) || card_held {
                    return Err(ApplyError::IdentityHeld);
                }
                self.runs.insert(&image.started.run);
                self.cards.insert(&image.started.card);
            }
            SessionEvent::CharterChangeNoted { .. }
            | SessionEvent::UnreadableSessionImported(_)
            | SessionEvent::RunUsageImported(_)
            | SessionEvent::CharterImported(_)
            | SessionEvent::SessionsImportCompleted => {}
        }
        Ok(())
    }

    /// The run's served total after the batch so far: what [`State::total`] reads, plus the
    /// batch's own moves.
    fn total(&self, base: &State, run: &RunId) -> Result<i128, ApplyError> {
        match self.served_total.get(run) {
            Some(total) => Ok(*total),
            None => Ok(i128::from(base.total(run)?)),
        }
    }
}
