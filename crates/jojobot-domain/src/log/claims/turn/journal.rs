//! **What a run says of itself**: the entries of its chronology, and jojobot's tally of its calls.

use super::*;
use crate::log::sessions::{Entry, Run};
use crate::memory::decline;
use crate::session::{
    BEAT_EXAMPLES, EntryId, JournalEntry, beat_text, mention::stored_in, parse_beat,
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
    pub entry: Entry,
}

impl Turn<'_> {
    /// **A run says one thing**, and what it is working on.
    pub fn journal(&mut self, said: Said) -> Result<Told, MemoryError> {
        let run = self.own()?;
        let before = self.record_of(&run);
        let focus = said
            .focus
            .as_deref()
            .map(|focus| stored_in(&self.now, focus))
            .transpose()?;
        self.first_write(&run, said.focus.as_deref().unwrap_or(&said.headline))?;
        let text = stored_in(&self.now, &said.entry)?;
        let entry = self.say(
            &run,
            JournalEntry::new(EntryId::drawn(), text, self.at, said.day),
        )?;
        if let Some(focus) = focus.filter(|_| before.is_some()) {
            self.focus(&run, &focus)?;
        }
        self.told(before, &entry)
    }

    /// **The newest thing it said, said again.**
    pub fn amend(&mut self, text: &str) -> Result<Told, MemoryError> {
        let run = self.own()?;
        let before = self.record_of(&run);
        let text = stored_in(&self.now, text)?;
        let held = self.runs.written(&run.0)?;
        held.takes_writes(self.at)?;
        let newest = held.entries.iter().rev().find(|entry| !entry.is_auto());
        let newest = newest.ok_or_else(|| {
            let say = format!(
                "run '{run}' has no entry of its own yet, so there is no newest one to amend: \
                 journal it instead. Only an entry the run wrote is amended, never a line jojobot \
                 wrote about its calls",
                run = run.0
            );
            MemoryError::from(decline("NoEntries", &run.0, say))
        })?;
        let entry = self.reword(&run, newest.id.clone(), &text, newest.touched)?;
        self.told(before, &entry)
    }

    pub(super) fn told(&self, before: Option<Run>, entry: &EntryId) -> Result<Told, MemoryError> {
        let gone = || MemoryError::StoredDamage {
            what: "the entry just written cannot be read back".into(),
            things: Vec::new(),
        };
        let after = self.record_of(&self.own()?).ok_or_else(gone)?;
        let entry = after.entry(entry).cloned();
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
    ) -> Result<(), MemoryError> {
        let run = self.own()?;
        self.first_write(&run, FRESH_FOCUS)?;
        // A line that a person has rewritten is theirs, and the class starts another.
        let mut lines = self.runs.written(&run.0)?.entries.iter().rev();
        let held = lines.find_map(|line| {
            let beat = parse_beat(phrase, line)?;
            (line.beat.as_deref() == Some(class)).then(|| (line.id.clone(), beat))
        });
        let (held, mut beat) =
            held.map_or_else(Default::default, |(line, beat)| (Some(line), beat));
        beat.count += 1;
        if beat.examples.len() < BEAT_EXAMPLES && !beat.examples.iter().any(|e| e == example) {
            beat.examples.push(example.to_string());
        }
        self.line(&run, held, class, beat_text(phrase, &beat), day)
    }
}
