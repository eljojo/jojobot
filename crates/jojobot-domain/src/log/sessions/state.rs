//! **The runs the log holds**, and the counts of their calls.

use crate::memory::MemoryError;
use std::collections::BTreeSet;

use jiff::{Timestamp, civil::Date};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Change, Entry, Run, SessionEvent, Verifier, Window};
use crate::log::claims::State as Claims;
use crate::log::shared_map::SharedMap;
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::session::history::{ChangeKind, Wording};
use crate::session::{JournalEntry, MINTED_NOTE_KEPT, RetiredBy, SessionState, no_such_run};
use crate::usage::{CallOutcome, Reset};

/// Why an event cannot apply. No act makes such an event, so a log that holds one is damaged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyError {
    #[error("the event names a run the State does not hold: {0:?}")]
    UnknownRun(RunId),
    #[error("the event names an entry the run {0:?} does not hold")]
    UnknownEntry(RunId),
    #[error("a run or a key of this name is already held: {0:?}")]
    Held(RunId),
    #[error("a call of {0} ended in no way a call ends")]
    Outcome(String),
}

/// The calls of one verb that ended one way, on one day, by a bot or by nobody.
pub type Calls = (Option<ObjectId>, Date, String, CallOutcome);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub(in crate::log) runs: SharedMap<RunId, Run>,
    /// The runs whose handle does not end in their name.
    pub(super) cards: SharedMap<SessionCardId, RunId>,
    /// Every key a run ever had. The one the run names opens it, and the others are told why not.
    pub(super) verifiers: SharedMap<Verifier, RunId>,
    /// Who last rewrote a bot's charter, when another bot did.
    pub(super) charters: SharedMap<ObjectId, (ObjectId, Timestamp)>,
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<(Calls, u64)>")]
    calls: SharedMap<Calls, u64>,
    pub(super) imported: bool,
    /// The newest change of a charter that an old log listed. Only who rewrote it last is kept
    /// by bot, and a stated clock must be past all of them.
    #[serde(default)]
    pub(super) charter_listed_until: Option<Timestamp>,
    /// What the log says of a run that no call can write, each shape once. It is served all the
    /// same, and the start names it.
    pub odd: BTreeSet<(RunId, String)>,
}

/// What a boot finds of its bot's runs, as a reader is served them.
#[derive(Debug, Default)]
pub struct Board {
    /// Every run still working. A bot may have several at once.
    pub live: Vec<Run>,
    /// The newest run that stopped and can go on.
    pub offerable: Option<Run>,
    /// The run that wrapped last, whose story is handed over.
    pub handover: Option<Run>,
}

/// Count `more`. A count that reached the largest number stays there.
pub(super) fn add(count: &mut u64, more: u64) {
    *count = count.saturating_add(more);
}

impl State {
    pub fn import_completed(&self) -> bool {
        self.imported
    }

    fn held(&mut self, run: &RunId) -> Result<&mut Run, ApplyError> {
        self.runs
            .get_mut(run)
            .ok_or_else(|| ApplyError::UnknownRun(run.clone()))
    }

    fn opens(&mut self, key: &Verifier, run: &RunId) -> Result<(), ApplyError> {
        if let Some(held) = self.verifiers.get(key) {
            return Err(ApplyError::Held(held.clone()));
        }
        self.verifiers.insert(key.clone(), run.clone());
        Ok(())
    }

    /// The run and the shape of an event that no call can write.
    fn odd<'e>(&self, event: &'e SessionEvent) -> Option<(&'e RunId, &'static str)> {
        let key = |run| self.runs.get(run).and_then(|held| held.key.as_ref());
        let entries = |run| self.runs.get(run).map(|held| &held.entries);
        match event {
            SessionEvent::SessionKeyIssued { run, .. } if key(run).is_some() => {
                Some((run, "a new key while it still held one"))
            }
            SessionEvent::SessionKeyRetired { run, verifier, .. } if key(run) != Some(verifier) => {
                Some((run, "the end of a key it did not hold"))
            }
            SessionEvent::JournalEntryWritten { run, ordinal, .. } => {
                let last = entries(run)?.last().map_or(0, |entry| entry.number);
                (last + 1 != *ordinal).then_some((run, "an entry out of its number"))
            }
            SessionEvent::JournalEntryRevised {
                run,
                entry,
                wording_ordinal,
                ..
            } => {
                let held = entries(run)?.iter().find(|held| held.id == *entry)?;
                (held.wording + 1 != *wording_ordinal)
                    .then_some((run, "a wording out of its number"))
            }
            SessionEvent::ServedCounted { run, chars, .. } => {
                let past = self.runs.get(run)?.served.checked_add(*chars).is_none();
                past.then_some((run, "a count past the largest number"))
            }
            _ => None,
        }
    }

    pub fn apply(&mut self, event: &SessionEvent) -> Result<(), ApplyError> {
        if let Some((run, shape)) = self.odd(event) {
            self.odd.insert((run.clone(), shape.into()));
        }
        match event {
            SessionEvent::SessionKeyIssued {
                run,
                bot,
                verifier,
                minted_at: at,
            } => {
                self.opens(verifier, run)?;
                let key = Some(verifier.clone());
                match self.runs.get_mut(run) {
                    // A key for a run that is there already is a resume of it.
                    Some(held) => {
                        (held.key, held.taken_at) = (key, Some(*at));
                        held.record(ChangeKind::Key, None, *at);
                    }
                    None => {
                        let noted = Run {
                            key,
                            ..Run::new(run.clone(), bot.clone(), *at)
                        };
                        self.runs.insert(run.clone(), noted);
                    }
                }
            }
            SessionEvent::SessionKeyRetired {
                run,
                by,
                at,
                replaced_by,
                ..
            } => {
                if let Some(key) = replaced_by {
                    self.opens(key, run)?;
                }
                let held = self.held(run)?;
                (held.key, held.ended, held.displaced_by) =
                    (replaced_by.clone(), Some((*by, *at)), None);
                if *by == RetiredBy::Resumed {
                    held.taken_at = Some(*at);
                }
                held.record(ChangeKind::Key, None, *at);
            }
            SessionEvent::SessionStarted(started) => {
                let noted = self.runs.remove(&started.run);
                if noted.as_ref().is_some_and(|noted| noted.wrote) {
                    return Err(ApplyError::Held(started.run.clone()));
                }
                let new = || Run::new(started.run.clone(), started.bot.clone(), started.started_at);
                self.insert(Run {
                    card: started.card.clone(),
                    wrote: true,
                    focus: started.focus.clone(),
                    started_at: started.started_at,
                    started_on: started.started_on,
                    timezone: started.timezone.clone(),
                    ..noted.unwrap_or_else(new)
                });
                let focus = Some(started.focus.clone());
                self.held(&started.run)?
                    .record(ChangeKind::Begin, focus, started.started_at);
            }
            SessionEvent::SessionChanged { run, change, at } => self.held(run)?.change(change, *at),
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
                ..
            } => {
                let said = JournalEntry {
                    beat: beat.clone(),
                    closing: *closing,
                    closing_focus: closing_focus.clone(),
                    ..JournalEntry::new(entry.clone(), text.clone(), *at, *on)
                };
                let held = self.held(run)?;
                held.entries.push(Entry {
                    said,
                    number: *ordinal,
                    wording: 1,
                    worded_at: *at,
                    worded: None,
                    before: Vec::new(),
                });
                held.record(ChangeKind::Entry, Some(entry.to_string()), *at);
            }
            SessionEvent::JournalEntryRevised {
                run,
                entry,
                wording_ordinal,
                text,
                touched,
                at,
                ..
            } => {
                let held = self.held(run)?;
                let found = held.entries.iter_mut().find(|held| held.id == *entry);
                let entry = found.ok_or_else(|| ApplyError::UnknownEntry(run.clone()))?;
                let own = std::mem::replace(&mut entry.said.text, text.clone());
                entry.before.push(Wording {
                    revision: std::mem::replace(&mut entry.wording, *wording_ordinal),
                    text: entry.worded.take().unwrap_or(own),
                    touched: std::mem::replace(&mut entry.said.touched, *touched),
                    written_at: std::mem::replace(&mut entry.worded_at, *at),
                });
                let kind = if entry.is_auto() {
                    ChangeKind::AmendBeat
                } else {
                    ChangeKind::AmendLast
                };
                let id = entry.id.to_string();
                held.record(kind, Some(id), *at);
            }
            SessionEvent::CharterChangeNoted { bot, by, at } => {
                self.charters.insert(bot.clone(), (by.clone(), *at));
            }
            SessionEvent::UsageCounted { key, increments } => {
                let word = |word: &Option<String>| word.clone().unwrap_or_default();
                let outcome =
                    CallOutcome::from_tokens(&key.outcome, &word(&key.fix_by), &word(&key.code));
                let outcome = outcome.ok_or_else(|| ApplyError::Outcome(key.verb.clone()))?;
                let calls = (key.bot.clone(), key.day, key.verb.clone(), outcome.clone());
                add(self.calls.entry(calls).or_default(), *increments);
                if let Some(run) = &key.run {
                    add(
                        self.held(run)?
                            .calls
                            .entry((key.verb.clone(), outcome))
                            .or_default(),
                        *increments,
                    );
                }
            }
            SessionEvent::ServedCounted { run, day, chars } => {
                let held = self.held(run)?;
                add(&mut held.served, *chars);
                add(held.served_on.entry(*day).or_default(), *chars);
            }
            SessionEvent::ServedReset {
                run,
                previous_total: total,
                at,
            } => {
                let held = self.held(run)?;
                held.served = held.served.saturating_sub(*total);
                held.resets.push(Reset {
                    total: *total,
                    at: *at,
                    day: held.day(),
                });
                held.record(ChangeKind::ServedReset, Some(total.to_string()), *at);
            }
            SessionEvent::ServedBaselineImported { run, chars } => {
                add(&mut self.held(run)?.served, *chars)
            }
            SessionEvent::UnreadableSessionImported(held) => {
                self.held(&held.run)?.keep_unreadable(held);
            }
            SessionEvent::SessionImported(image) => self.import(image)?,
            SessionEvent::RunUsageImported(usage) => self.import_calls(usage)?,
            SessionEvent::CharterImported(charter) => self.import_charter(charter),
            SessionEvent::SessionsImportCompleted => self.imported = true,
        }
        Ok(())
    }

    pub(super) fn insert(&mut self, run: Run) {
        if run.card.0 != run.run.0 {
            self.cards.insert(run.card.clone(), run.run.clone());
        }
        self.runs.insert(run.run.clone(), run);
    }

    /// The run of this name, or of the handle that ends in it.
    pub fn run(&self, name: &str) -> Option<&Run> {
        let card = self.cards.get(&SessionCardId(name.into())).cloned();
        self.runs.get(&card.unwrap_or_else(|| RunId(name.into())))
    }

    /// [`State::run`], where a run that wrote nothing for a week is gone.
    pub fn named(&self, name: &str, now: Timestamp) -> Option<&Run> {
        self.run(name).filter(|run| run.is_kept(now))
    }

    /// The run of this name, once it has written.
    pub fn written(&self, name: &str) -> Result<&Run, MemoryError> {
        let held = self.run(name).filter(|run| run.wrote);
        held.ok_or_else(|| no_such_run(name))
    }

    /// The run `key` opens, or opened until it was taken away.
    fn of_key(&self, key: &str, now: Timestamp) -> Option<&Run> {
        self.runs
            .get(self.verifiers.get(&Verifier::of(key))?)
            .filter(|run| run.is_kept(now))
    }

    pub fn opened_by(&self, key: &str, now: Timestamp) -> Option<&Run> {
        self.of_key(key, now)
            .filter(|run| run.key == Some(Verifier::of(key)))
    }

    /// The run `key` opened until it was taken away, how, and when.
    pub fn closed_to(&self, key: &str, now: Timestamp) -> Option<(&Run, RetiredBy, Timestamp)> {
        let run = self
            .of_key(key, now)
            .filter(|run| run.key != Some(Verifier::of(key)))?;
        run.ended.map(|(by, at)| (run, by, at))
    }

    /// Whether `key` was handed to a run that never wrote. Its note stays past the week in
    /// which the key opens it.
    pub fn never_wrote(&self, key: &str) -> bool {
        let run = self.verifiers.get(&Verifier::of(key));
        run.and_then(|run| self.runs.get(run))
            .is_some_and(|run| !run.wrote)
    }

    /// The wrapped run that `code` reopens, once.
    pub fn offered_to(&self, code: &str) -> Option<&Run> {
        let offered = Window::Offered(Verifier::of(code));
        self.runs.values().find(|run| run.window == offered)
    }

    /// Every run that wrote, of every bot, the newest start first.
    pub fn all(&self) -> Vec<&Run> {
        let mut runs: Vec<&Run> = self.runs.values().filter(|run| run.wrote).collect();
        runs.sort_by(|a, b| (b.started_at, &b.card).cmp(&(a.started_at, &a.card)));
        runs
    }

    /// The run an agent wrapped last, other than `but`. An agent that wrapped one hosts no other.
    pub fn wrapped_by(&self, agent: &str, but: Option<&RunId>) -> Option<&Run> {
        let wrapped = self.runs.values().filter(|run| {
            run.state == SessionState::Wrapped && Some(&run.run) != but && run.was_run_by(agent)
        });
        wrapped.max_by_key(|run| run.wrapped_at())
    }

    /// How many calls each bot made of each verb on each day, by how they ended.
    pub fn calls(&self) -> impl Iterator<Item = (&Calls, u64)> {
        self.calls.iter().map(|(calls, count)| (calls, *count))
    }

    /// The runs of `bot` that wrote, the newest start first.
    pub fn of(&self, bot: &ObjectId) -> Vec<&Run> {
        self.all()
            .into_iter()
            .filter(|run| run.bot == *bot)
            .collect()
    }

    /// When each run of `bot` that wrote began, the newest first.
    pub fn starts(&self, bot: &ObjectId) -> Vec<Timestamp> {
        self.of(bot).into_iter().map(|run| run.started_at).collect()
    }

    /// The runs of `bot` that a key still opens and no reader calls over, by name.
    pub fn open(&self, bot: &ObjectId, now: Timestamp) -> Vec<&Run> {
        let open = |run: &&Run| {
            let over = run.wrote && run.read_state(now, None) != SessionState::Active;
            run.bot == *bot && run.key.is_some() && !over && run.is_kept(now)
        };
        self.runs.values().filter(open).collect()
    }

    /// Who last rewrote the charter of `bot`, and when, when another bot did.
    pub fn charter_change(&self, bot: &ObjectId) -> Option<&(ObjectId, Timestamp)> {
        self.charters.get(bot)
    }

    /// The runs of `bot` as a boot finds them. Nothing is closed by it.
    pub fn board(
        &self,
        claims: &Claims,
        bot: &ObjectId,
        now: Timestamp,
        today: Option<Date>,
    ) -> Board {
        let runs = self.of(bot);
        let shown = |run: &&Run| run.shown(claims, now, today);
        let live = |run: &&&Run| run.read_state(now, today) == SessionState::Active;
        let wrapped = |run: &&&Run| run.state == SessionState::Wrapped;
        Board {
            live: runs.iter().filter(live).map(shown).collect(),
            offerable: runs
                .iter()
                .find(|run| run.is_offerable(now, today))
                .map(shown),
            handover: runs
                .iter()
                .filter(wrapped)
                .max_by_key(|run| run.wrapped_at())
                .map(shown),
        }
    }

    /// The newest moment of a run on `day` or after it.
    pub fn newest_stamp_from(&self, day: Date) -> Option<Timestamp> {
        let of_run = |run: &Run| {
            let ended = run.ended.map(|(_, at)| at);
            let own = [Some(run.started_at), run.charter_told, run.taken_at, ended];
            // An imported entry has stamps that no change of its run names.
            let said = run.entries.iter().flat_map(|entry| {
                let before = entry.before.iter();
                let before = before.flat_map(|was| [Some(was.written_at), was.touched]);
                [Some(entry.at), entry.touched, Some(entry.worded_at)]
                    .into_iter()
                    .chain(before)
            });
            own.into_iter()
                .chain(run.changes.iter().map(|change| change.written_at))
                .chain(said)
                .flatten()
                .max()
        };
        let stamps = self.runs.values().filter_map(of_run);
        stamps
            .chain(self.charters.values().map(|(_, at)| *at))
            .chain(self.charter_listed_until)
            .filter(|at| at.to_zoned(jiff::tz::TimeZone::UTC).date() >= day)
            .max()
    }
}

impl Run {
    fn is_kept(&self, now: Timestamp) -> bool {
        self.wrote || now.duration_since(self.started_at) <= MINTED_NOTE_KEPT
    }

    fn change(&mut self, change: &Change, at: Timestamp) {
        let (kind, value) = match change {
            Change::Focus(focus) => {
                self.focus = focus.clone();
                (ChangeKind::Focus, Some(focus.clone()))
            }
            Change::Timezone(zone) => {
                self.timezone = zone.clone();
                (ChangeKind::Timezone, zone.clone())
            }
            Change::StatedDay(day) => {
                *if self.wrote {
                    &mut self.stated_day
                } else {
                    &mut self.started_on
                } = *day;
                (ChangeKind::StatedDay, day.map(|day| day.to_string()))
            }
            Change::TakenOn(day) => return self.taken_on = Some(*day),
            Change::Agent(agent) => {
                self.agent = Some(agent.clone());
                (ChangeKind::Agent, Some(agent.clone()))
            }
            Change::WrapWindow(window) => {
                self.window = window.clone();
                let word = match window {
                    Window::Offered(_) => Some("offered".into()),
                    Window::Open(_) => Some("open".into()),
                    Window::Closed => None,
                };
                (ChangeKind::WrapWindow, word)
            }
            Change::CharterTold(told) => {
                self.charter_told = Some(*told);
                (ChangeKind::CharterTold, Some(told.to_string()))
            }
            Change::State {
                state,
                displaced_by,
                ..
            } => {
                (self.state, self.displaced_by) = (*state, displaced_by.clone());
                if state.is_terminal() {
                    self.window = Window::Closed;
                }
                (ChangeKind::State, Some(state.as_token().into()))
            }
        };
        self.record(kind, value, at);
    }
}

#[cfg(test)]
mod imported_tests;
#[cfg(test)]
mod odd_tests;
