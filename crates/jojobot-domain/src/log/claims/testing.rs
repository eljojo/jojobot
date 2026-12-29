//! What only the cases call.

use super::*;

impl Record {
    /// How many times the claim was revised after it was made.
    pub fn revisions(&self) -> usize {
        self.history.len() - 1
    }
}

impl State {
    /// The state after `events`, from nothing.
    pub fn replay<'a>(events: impl IntoIterator<Item = &'a Event<ClaimEvent>>) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply(event);
        }
        state
    }

    /// **Where in the log each write of one key of a thing sits**, oldest first.
    pub fn write_positions(&self, subject: &ObjectId, key: &KeyId) -> Vec<Position> {
        self.streams
            .get(&(self.survivor(subject).clone(), key.clone()))
            .map_or_else(Vec::new, |stream| {
                stream.iter().map(|write| write.position).collect()
            })
    }

    /// **The writes of an object's own row that an import observed**, under that
    /// object and in the order they arrived. A thing folded into another keeps its
    /// own; they are read under the key they were written for.
    pub fn observed_writes(&self, object: &ObjectId) -> &[ObservedWrite] {
        self.observed.get(object).map_or(&[], Vec::as_slice)
    }

    /// Every declaration of a kind, oldest first.
    pub fn declarations_of(&self, kind: &ObjectId) -> &[DeclaredType] {
        self.declarations.get(kind).map_or(&[], Vec::as_slice)
    }
}
