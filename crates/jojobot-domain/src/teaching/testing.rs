//! Lessons as a case tells them past the verbs: over the same memory and the same writer.

use std::collections::{BTreeMap, BTreeSet};

use crate::actor::Actor;
use crate::log::RunId;
use crate::log::claims::{Reads, Writes};
use crate::memory::MemoryError;

#[derive(Clone)]
pub struct Lessons {
    pub reads: Reads,
    pub writes: Writes,
}

impl Lessons {
    /// Tell a run these lessons, and answer the ones it is told: none when it was told one before.
    pub async fn tell(&self, run: &str, lessons: &[&str]) -> Result<BTreeSet<String>, MemoryError> {
        let lessons: BTreeSet<_> = lessons.iter().map(|lesson| lesson.to_string()).collect();
        let (by, run) = (Actor::System("jojobot".into()), RunId(run.into()));
        self.writes
            .keep(by, Some(run.0.clone()), move |turn| {
                let before = turn.tell(&run, &lessons);
                Ok(if before.is_empty() {
                    lessons
                } else {
                    BTreeSet::new()
                })
            })
            .await
    }

    /// What the run was told is told again.
    pub async fn forget(&self, run: &str) -> Result<(), MemoryError> {
        let (by, run) = (Actor::System("jojobot".into()), RunId(run.into()));
        self.writes
            .keep(by, Some(run.0.clone()), move |turn| {
                turn.forget_teachings(&run);
                Ok(())
            })
            .await
    }

    pub fn told(&self, run: &str, lesson: &str) -> Result<bool, MemoryError> {
        let run = RunId(run.into());
        self.reads.over(|view| view.teaching.told(&run, lesson))
    }

    /// Every lesson each run was told and has not forgotten.
    pub fn all(&self) -> Result<BTreeMap<RunId, BTreeSet<String>>, MemoryError> {
        self.reads.over(|view| view.teaching.all().clone())
    }
}
