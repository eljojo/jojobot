//! **Lessons as events, and what they add up to.** Meaning is fixed when an event is written: a
//! later change of it is a new kind of event or a dated version, never a second reading of an old
//! one.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::log::RunId;

/// One fact about teaching, complete when written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeachingEvent {
    /// The run was told the lesson at `taught_at`.
    Recorded {
        run: RunId,
        domain: String,
        taught_at: Timestamp,
    },
    /// Everything the run was told is forgotten, so it is told again.
    Cleared { run: RunId },
}

/// **The lessons each run was told**, and when the newest of them was, forgotten ones too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    told: BTreeMap<RunId, BTreeSet<String>>,
    newest: Option<Timestamp>,
}

impl State {
    /// The one interpreter: it keeps what the event says and asks nothing of it.
    pub fn apply(&mut self, event: &TeachingEvent) {
        match event {
            TeachingEvent::Recorded {
                run,
                domain,
                taught_at,
            } => {
                let told = self.told.entry(run.clone()).or_default();
                told.insert(domain.clone());
                self.newest = self.newest.max(Some(*taught_at));
            }
            TeachingEvent::Cleared { run } => drop(self.told.remove(run)),
        }
    }

    /// Whether the run was told the lesson, and has not forgotten it.
    pub fn told(&self, run: &RunId, lesson: &str) -> bool {
        self.told.get(run).is_some_and(|told| told.contains(lesson))
    }

    /// Every lesson each run was told and has not forgotten.
    pub fn all(&self) -> &BTreeMap<RunId, BTreeSet<String>> {
        &self.told
    }

    /// When the newest lesson was told.
    pub fn newest(&self) -> Option<Timestamp> {
        self.newest
    }
}

#[cfg(test)]
mod tests;
