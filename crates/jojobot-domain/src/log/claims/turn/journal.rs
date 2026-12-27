//! **What a run says of itself**: the entries of its chronology, and jojobot's tally of its calls.

use super::*;
use crate::log::sessions::Run;
use crate::session::{
    BEAT_EXAMPLES, Beat, EntryId, JournalEntry, NewEntry, SessionError, beat_text, beats_of,
    mention::stored_in,
};
use crate::text::FRESH_FOCUS;

/// One entry, as its run says it.
#[derive(Debug, Clone)]
pub struct Said {
    pub entry: String,
    /// What the run is working on from now on.
    pub focus: Option<String>,
    /// The entry in one line, which names a run that wrote nothing before.
    pub headline: String,
    pub day: Option<Date>,
}

/// An entry on the chronology, and the run before and after it.
#[derive(Debug)]
pub struct Told {
    /// None when the run had written nothing.
    pub before: Option<Run>,
    pub after: Run,
    pub entry: JournalEntry,
}

impl Turn<'_> {
    /// The run that writes.
    pub(super) fn own(&self) -> Result<RunId, SessionError> {
        self.run
            .clone()
            .ok_or_else(|| SessionError::Refused("no run is writing".into()))
    }

    /// **A run says one thing**, and what it is working on.
    pub fn journal(&mut self, said: Said) -> Result<Told, SessionError> {
        let (run, at) = (self.own()?, self.at);
        let before = self.record_of(&run)?;
        let focus = said
            .focus
            .as_deref()
            .map(|focus| stored_in(&self.now, focus))
            .transpose()?;
        self.first_write(&run, said.focus.as_deref().unwrap_or(&said.headline))?;
        let new = NewEntry::manual(stored_in(&self.now, &said.entry)?, at, said.day);
        let entry =
            self.to_runs(|runs| sessions::prepare_append(runs, &run, EntryId::drawn(), new))?;
        if let Some(focus) = focus.filter(|_| before.is_some()) {
            self.to_runs(|runs| sessions::prepare_focus(runs, &run, &focus, at))?;
        }
        self.told(before, &entry)
    }

    /// **The newest thing it said, said again.**
    pub fn amend(&mut self, text: &str) -> Result<Told, SessionError> {
        let (run, at) = (self.own()?, self.at);
        let before = self.record_of(&run)?;
        let text = stored_in(&self.now, text)?;
        let entry = self.to_runs(|runs| sessions::prepare_amend_last(runs, &run, &text, at))?;
        self.told(before, &entry)
    }

    pub(super) fn told(&self, before: Option<Run>, entry: &EntryId) -> Result<Told, SessionError> {
        let gone = || SessionError::Unreadable {
            what: "the entry just written".into(),
        };
        let after = self.record_of(&self.own()?)?.ok_or_else(gone)?;
        let entry = after.entries.iter().find(|held| held.id == *entry).cloned();
        Ok(Told {
            entry: entry.ok_or_else(gone)?,
            before,
            after,
        })
    }

    /// **One more call of a class**, on the one line a run has for it. The line is jojobot's, so it
    /// never names a run that wrote nothing before.
    pub fn tally(
        &mut self,
        (class, phrase): (&str, &str),
        example: &str,
        day: Option<Date>,
    ) -> Result<(), SessionError> {
        let (run, at) = (self.own()?, self.at);
        self.first_write(&run, FRESH_FOCUS)?;
        let held = beats_of(&sessions::session(&self.runs, &run)?.entries).remove(class);
        let fresh = || Beat {
            entry: EntryId::drawn(),
            count: 0,
            examples: Vec::new(),
        };
        let mut beat = held.unwrap_or_else(fresh);
        beat.count += 1;
        if beat.examples.len() < BEAT_EXAMPLES && !beat.examples.iter().any(|e| e == example) {
            beat.examples.push(example.to_string());
        }
        // A line the run has for the class already is rewritten in place.
        let line = NewEntry::beat(class, beat_text(phrase, &beat), at, day);
        self.to_runs(|runs| sessions::prepare_append(runs, &run, beat.entry, line))
            .map(drop)
    }
}
