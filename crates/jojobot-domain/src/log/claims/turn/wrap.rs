//! **A run ends**: the story it tells, the vouchers and roles it held, its key, and the window in
//! which a code reopens it, saved as one.

use super::*;
use crate::log::sessions::{Verifier, Window};
use crate::session::{
    EntryId, JournalEntry, NewEntry, SessionState, mention::stored_in, normalize_entry,
};

/// What a wrap came to.
#[derive(Debug)]
pub struct Wrapped {
    /// The closing entry, and the run before the call and after it.
    pub story: Told,
    /// The same story was told by an earlier wrap, and is not told twice.
    pub told_before: bool,
    pub roles: Vec<EntityId>,
    pub vouchers_voided: usize,
}

impl Turn<'_> {
    /// **Wrap `run` with `story`.** `headline` is the story in one line, which names a run that
    /// wrote nothing before, and `code` reopens the run once.
    pub fn wrap(
        &mut self,
        bot: &EntityId,
        story: &str,
        headline: &str,
        day: Option<Date>,
        code: &str,
    ) -> Result<Wrapped, Refused> {
        let run = self.own()?;
        let (at, before) = (self.at, self.record_of(&run)?);
        self.first_write(&run, headline)?;
        let story = stored_in(&self.now, &normalize_entry(story))?;
        let held = sessions::session(&self.runs, &run)?;
        let told = |entry: &&JournalEntry| entry.closing && !entry.is_auto() && entry.text == story;
        let told = held
            .entries
            .iter()
            .rev()
            .find(told)
            .map(|entry| entry.id.clone());
        let told_before = told.is_some();
        let entry = match told {
            Some(told) => told,
            None => {
                // The focus a run closes on is part of its story, unless the story says no more.
                let focus = self.record_of(&run)?.map(|run| normalize_entry(&run.focus));
                let focus = focus.filter(|focus| !focus.is_empty() && focus != headline);
                let (entry, told) = (EntryId::drawn(), NewEntry::manual(&story, at, day));
                self.to_runs(|runs| {
                    sessions::prepare_append(runs, &run, entry, told.closing(focus))
                })?
            }
        };
        let vouchers_voided = self.void_vouchers(&run.0)?;
        let today = day.unwrap_or(at.to_zoned(jiff::tz::TimeZone::UTC).date());
        let roles = self.release_roles(bot, &run.0, today)?;
        self.to_runs(|runs| sessions::prepare_close(runs, &run, SessionState::Wrapped, None, at))?;
        // A second wrap closes the window the first one opened, and opens none.
        if held.state != SessionState::Wrapped {
            let offered = Window::Offered(Verifier::of(code));
            self.to_runs(|runs| sessions::prepare_wrap_window(runs, &run, offered, at))?;
        }
        let story = self.told(before, &entry)?;
        Ok(Wrapped {
            story,
            told_before,
            roles,
            vouchers_voided,
        })
    }
}
