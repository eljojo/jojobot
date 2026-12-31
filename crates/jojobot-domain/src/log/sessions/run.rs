//! **A run**: one sitting of a bot, from the key it is opened with to the story it ends on.

use crate::memory::MemoryError;
use std::collections::BTreeMap;
use std::ops::Deref;

use jiff::{Timestamp, civil::Date};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Unreadable, Verifier, Window};
use crate::log::claims::State as Claims;
use crate::log::shared_map::SharedMap;
use crate::log::{ObjectId, RunId, SessionCardId};
use crate::session::history::{ChangeKind, SessionChange, Wording};
use crate::session::{self, EntryId, JournalEntry, RetiredBy, SessionState, mention::rendered_in};
use crate::usage::{CallOutcome, Reset};

/// What a run said, with how it said it before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    #[serde(flatten)]
    pub said: JournalEntry,
    /// Its number in the chronology, and the number of the way it is worded now.
    pub number: u64,
    pub wording: u64,
    pub worded_at: Timestamp,
    /// The text of the newest wording, where an imported entry kept one that differs from its own
    /// text. The entry reads its own.
    pub worded: Option<String>,
    pub before: Vec<Wording>,
}

impl Deref for Entry {
    type Target = JournalEntry;
    fn deref(&self) -> &JournalEntry {
        &self.said
    }
}

impl Entry {
    /// Every way it was worded, oldest first.
    pub fn wordings(&self) -> impl Iterator<Item = Wording> {
        let now = Wording {
            revision: self.wording,
            text: self.worded.as_ref().unwrap_or(&self.said.text).clone(),
            touched: self.touched,
            written_at: self.worded_at,
        };
        self.before.iter().cloned().chain([now])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Run {
    /// What others call it, which opens nothing.
    pub run: RunId,
    /// What its handle ends in: the same name, but for a run older than the log.
    pub card: SessionCardId,
    pub bot: ObjectId,
    /// Whether it wrote anything. A run that did not is known by its key alone.
    pub wrote: bool,
    pub focus: String,
    pub started_at: Timestamp,
    pub started_on: Option<Date>,
    pub timezone: Option<String>,
    /// The day it says it is in, once that is another one than it started on.
    pub stated_day: Option<Date>,
    pub charter_told: Option<Timestamp>,
    pub key: Option<Verifier>,
    /// How and when a key was last taken from it.
    pub ended: Option<(RetiredBy, Timestamp)>,
    /// When a resume last took it back, and the day that resume stated.
    pub taken_at: Option<Timestamp>,
    pub taken_on: Option<Date>,
    pub state: SessionState,
    pub displaced_by: Option<RunId>,
    pub window: Window,
    pub agent: Option<String>,
    pub entries: Vec<Entry>,
    pub changes: Vec<SessionChange>,
    pub unreadable: Vec<Unreadable>,
    /// What it was served since its context was last compacted, and on each day.
    pub served: u64,
    pub served_on: BTreeMap<Date, u64>,
    pub resets: Vec<Reset>,
    #[serde(with = "crate::log::shared_map::entries")]
    #[schemars(with = "Vec<((String, CallOutcome), u64)>")]
    pub(crate) calls: SharedMap<(String, CallOutcome), u64>,
}

impl Run {
    pub(super) fn new(run: RunId, bot: ObjectId, started_at: Timestamp) -> Self {
        Run {
            card: SessionCardId(run.0.clone()),
            run,
            bot,
            wrote: false,
            focus: String::new(),
            started_at,
            started_on: None,
            timezone: None,
            stated_day: None,
            charter_told: None,
            key: None,
            ended: None,
            taken_at: None,
            taken_on: None,
            state: SessionState::Active,
            displaced_by: None,
            window: Window::Closed,
            agent: None,
            entries: Vec::new(),
            changes: Vec::new(),
            unreadable: Vec::new(),
            served: 0,
            served_on: BTreeMap::new(),
            resets: Vec::new(),
            calls: SharedMap::default(),
        }
    }

    pub(super) fn record(&mut self, changed: ChangeKind, value: Option<String>, at: Timestamp) {
        if self.wrote {
            let ordinal = self.changes.last().map_or(0, |last| last.ordinal) + 1;
            self.changes.push(SessionChange {
                ordinal,
                changed: Some(changed),
                value,
                written_at: Some(at),
            });
        }
    }

    /// The day it is in.
    pub fn day(&self) -> Option<Date> {
        self.stated_day.or(self.started_on)
    }

    /// When it was handed its charter: at its start, unless it says another moment.
    pub fn charter_told(&self) -> Timestamp {
        self.charter_told.unwrap_or(self.started_at)
    }

    /// The newest moment it has to show for itself. A resume is a write too.
    pub fn last_beat(&self) -> Timestamp {
        let said = self
            .entries
            .iter()
            .flat_map(|entry| [Some(entry.at), entry.touched]);
        said.chain([self.taken_at])
            .flatten()
            .max()
            .unwrap_or(self.started_at)
    }

    /// The newest day it wrote on, or the day it began on. The day it says it is in is no beat.
    pub fn last_beat_on(&self) -> Option<Date> {
        self.entries
            .iter()
            .filter_map(|entry| entry.on)
            .max()
            .max(self.taken_on)
            .or(self.started_on)
    }

    /// **How a reader calls it**: a run left active that went quiet is abandoned. It is judged by
    /// the day the caller states, or else by its own, or else by the clock.
    pub fn read_state(&self, now: Timestamp, frame: Option<Date>) -> SessionState {
        let quiet = match (frame.or(self.stated_day), self.last_beat_on()) {
            (Some(today), Some(last)) => today > session::keeps_working_until(last),
            _ => now.duration_since(self.last_beat()) >= session::ABANDONED_AFTER,
        };
        match self.state == SessionState::Active && quiet {
            true => SessionState::Abandoned,
            false => self.state,
        }
    }

    /// Whether a boot brings it up: it stopped, and not long ago.
    pub fn is_offerable(&self, now: Timestamp, frame: Option<Date>) -> bool {
        self.read_state(now, frame) == SessionState::Abandoned
            && match (frame.or(self.stated_day), self.last_beat_on()) {
                (Some(today), Some(last)) => today <= session::still_offered_until(last),
                _ => now.duration_since(self.last_beat()) < session::OFFER_ABANDONED_WITHIN,
            }
    }

    /// Whether it takes a write at `now`, or why it does not. A run that stated its day is over by
    /// that day alone, however long the clock has run on.
    pub fn takes_writes(&self, now: Timestamp) -> Result<(), MemoryError> {
        let state = self.read_state(now, self.day());
        let reopened = state == SessionState::Wrapped && matches!(self.window, Window::Open(_));
        if state == SessionState::Active
            || reopened && self.window_ends_at().is_none_or(|end| now < end)
        {
            return Ok(());
        }
        let displaced_by = self.displaced_by.as_ref().map(|by| by.0.as_str());
        Err(session::closed(&self.run.0, state, displaced_by))
    }

    /// The story it ended on. A run from before stories were marked has it on the entry that
    /// keeps the focus.
    pub fn closing_entry(&self) -> Option<&Entry> {
        let newest = |tells: fn(&&Entry) -> bool| self.entries.iter().rev().find(tells);
        newest(|entry| entry.closing).or_else(|| newest(|entry| entry.closing_focus.is_some()))
    }

    pub fn wrapped_at(&self) -> Timestamp {
        self.closing_entry()
            .map_or_else(|| self.last_beat(), |entry| entry.at)
    }

    /// When its wrap window ends, while it has one.
    pub fn window_ends_at(&self) -> Option<Timestamp> {
        let open = jiff::SignedDuration::from_hours(session::WRAP_WINDOW_HOURS);
        (self.window != Window::Closed).then(|| self.wrapped_at().checked_add(open).ok())?
    }

    /// Whether `agent` ran it at any time.
    pub fn was_run_by(&self, agent: &str) -> bool {
        self.agent.as_deref() == Some(agent)
            || self.changes.iter().any(|change| {
                change.changed == Some(ChangeKind::Agent) && change.value.as_deref() == Some(agent)
            })
    }

    /// What its compactions set back, and what it was served in its whole life.
    pub fn served_lifetime(&self) -> u64 {
        self.resets.iter().fold(self.served, |served, reset| {
            served.saturating_add(reset.total)
        })
    }

    pub fn entry(&self, entry: &EntryId) -> Option<&Entry> {
        self.entries.iter().find(|held| held.id == *entry)
    }

    /// **The run as a reader is served it**: its words name things as they are called today, and
    /// one that went quiet is abandoned.
    pub fn shown(&self, claims: &Claims, now: Timestamp, frame: Option<Date>) -> Run {
        let mut run = Run {
            state: self.read_state(now, frame),
            ..self.clone()
        };
        run.focus = rendered_in(claims, &run.focus);
        for entry in &mut run.entries {
            entry.said.text = rendered_in(claims, &entry.said.text);
        }
        run
    }
}
