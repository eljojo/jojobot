//! **What a change does to a run.** Every act on a run is one of these, and each is decided over
//! the runs as this change has them.

use super::*;
use crate::log::SessionCardId;
use crate::log::sessions::{Change as Changed, Run, SessionEvent, Started, UsageKey, Window};
use crate::session::{
    EntryId, JournalEntry, SessionError, mention::stored_in, normalize_entry, validate_entry,
    validate_focus,
};
use crate::usage::Call;

/// One thing a call leaves to count.
#[derive(Debug, Clone)]
pub enum Counted {
    Call(Call, Date),
    Served { run: String, chars: u64, day: Date },
}

impl Turn<'_> {
    /// Make `event` part of this change.
    pub(in crate::log) fn file(&mut self, event: SessionEvent) -> Result<(), SessionError> {
        self.runs
            .apply(&event)
            .map_err(|error| SessionError::Store(error.to_string()))?;
        self.change.beside.push(Member::Sessions(self.said(event)));
        Ok(())
    }

    pub(super) fn set(&mut self, run: &RunId, change: Changed) -> Result<(), SessionError> {
        self.file(SessionEvent::SessionChanged {
            run: run.clone(),
            change,
            at: self.at,
        })
    }

    /// The run that writes.
    pub(super) fn own(&self) -> Result<RunId, SessionError> {
        self.run
            .clone()
            .ok_or_else(|| SessionError::Refused("no run is writing".into()))
    }

    /// `run`, when it takes a write.
    fn writing(&self, run: &RunId) -> Result<&Run, SessionError> {
        let held = self.runs.written(&run.0)?;
        held.takes_writes(self.at).map(|()| held)
    }

    /// The record of a run, as a reader is served it, once it has written.
    pub fn record_of(&self, run: &RunId) -> Option<Run> {
        let held = self.runs.written(&run.0).ok()?;
        Some(held.shown(&self.now, self.at, None))
    }

    /// **A new run of `bot` ends the window of every run of it that wrapped**: when it begins, and
    /// again at its first write, because one it began beside can have wrapped since.
    pub(super) fn end_windows(&mut self, bot: &ObjectId) -> Result<(), SessionError> {
        let wrapped = self
            .runs
            .of(bot)
            .into_iter()
            .filter(|run| run.window != Window::Closed);
        let wrapped: Vec<_> = wrapped.map(|run| run.run.clone()).collect();
        wrapped
            .iter()
            .try_for_each(|run| self.set(run, Changed::WrapWindow(Window::Closed)))
    }

    /// **A run's first write makes its record**, which says that the run began when its key was
    /// handed out, so nothing it keeps reads as older than the run.
    pub fn first_write(&mut self, run: &RunId, focus: &str) -> Result<(), SessionError> {
        let missing = || SessionError::UnknownSession {
            attempted: run.0.clone(),
        };
        let held = self.runs.run(&run.0).ok_or_else(missing)?;
        if held.wrote {
            return Ok(());
        }
        let focus = stored_in(&self.now, focus).unwrap_or_else(|_| focus.to_string());
        validate_focus(&focus)?;
        let (told, at) = (held.charter_told(), held.started_at);
        let started = Started {
            run: held.run.clone(),
            card: SessionCardId(run.0.clone()),
            bot: held.bot.clone(),
            focus: focus.trim().into(),
            started_at: at,
            timezone: held.timezone.clone(),
            started_on: held.started_on,
        };
        self.end_windows(&started.bot)?;
        self.file(SessionEvent::SessionStarted(started))?;
        self.file(SessionEvent::SessionChanged {
            run: run.clone(),
            change: Changed::CharterTold(told),
            at,
        })
    }

    /// Set what `run` works on.
    pub(super) fn focus(&mut self, run: &RunId, focus: &str) -> Result<(), SessionError> {
        validate_focus(focus)?;
        self.writing(run)?;
        self.set(run, Changed::Focus(focus.trim().into()))
    }

    /// Put `said` at the end of the chronology of `run`.
    pub(super) fn say(&mut self, run: &RunId, said: JournalEntry) -> Result<EntryId, SessionError> {
        validate_entry(&said.text)?;
        let last = self.writing(run)?.entries.last();
        let ordinal = last.map_or(0, |entry| entry.number) + 1;
        let JournalEntry {
            id,
            at,
            on,
            text,
            beat,
            closing,
            closing_focus,
            ..
        } = said;
        self.file(SessionEvent::JournalEntryWritten {
            run: run.clone(),
            entry: id.clone(),
            ordinal,
            at,
            on,
            text: normalize_entry(&text),
            beat,
            closing,
            closing_focus,
        })?;
        Ok(id)
    }

    /// Say `entry` again in other words, in its place.
    pub(super) fn reword(
        &mut self,
        run: &RunId,
        entry: EntryId,
        text: &str,
        touched: Option<Timestamp>,
    ) -> Result<EntryId, SessionError> {
        validate_entry(text)?;
        let held = self.writing(run)?.entry(&entry);
        let wording_ordinal = held.map_or(1, |held| held.wording) + 1;
        self.file(SessionEvent::JournalEntryRevised {
            run: run.clone(),
            entry: entry.clone(),
            wording_ordinal,
            text: normalize_entry(text),
            touched,
            at: self.at,
        })?;
        Ok(entry)
    }

    /// jojobot's own line of a class: the one the run has, said again, or else a new one.
    pub(super) fn line(
        &mut self,
        run: &RunId,
        held: Option<EntryId>,
        class: &str,
        text: String,
        day: Option<Date>,
    ) -> Result<(), SessionError> {
        let at = self.at;
        let new = JournalEntry::new(EntryId::drawn(), text, at, day);
        match held {
            Some(entry) => self.reword(run, entry, &new.text, Some(at)),
            None => self.say(
                run,
                JournalEntry {
                    beat: Some(class.into()),
                    ..new
                },
            ),
        }
        .map(drop)
    }

    /// Keep the moment a run was handed its charter.
    pub fn charter_told(&mut self, run: &RunId, told: Timestamp) -> Result<(), SessionError> {
        self.set(run, Changed::CharterTold(told))
    }

    /// Count what one call came to.
    pub fn count(&mut self, counted: Counted) -> Result<(), SessionError> {
        match counted {
            Counted::Served { run, chars, day } => self.file(SessionEvent::ServedCounted {
                run: RunId(run),
                day,
                chars,
            }),
            Counted::Call(call, day) => {
                let bot = |bot: &EntityId| self.now.resolve(bot.as_str()).cloned();
                let (outcome, fix_by, code) = call.outcome.tokens();
                let word = |word: &str| Some(word.to_string()).filter(|word| !word.is_empty());
                let key = UsageKey {
                    bot: call.bot.as_ref().and_then(bot),
                    run: call.run.map(RunId),
                    day,
                    outcome: outcome.into(),
                    fix_by: word(fix_by),
                    code: word(code),
                    verb: call.verb,
                };
                self.file(SessionEvent::UsageCounted { key, increments: 1 })
            }
        }
    }
}
