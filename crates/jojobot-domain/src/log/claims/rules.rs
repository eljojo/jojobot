//! **The rules of a bot that hold a seat**, answered from the state alone.
//!
//! A starred rule rides the bot's boot, and the bot has only so many seats
//! ([`memory::seats`]). The admission of a new star asks how many seats are in
//! use and which rules hold them. This is that one question: a narrow read of
//! the records, not a second representation of a claim.
//!
//! Which record is a rule ([`review::is_rule`]), which is starred and which is
//! older ([`seats`]) are asked of the claim as a read serves it, so the admission
//! and the boot give one answer.

use super::{ObjectId, RecordId, State};
use crate::memory::{self, FactStatus, review, seats};

/// A record a thing holds, as a refusal of a full thing names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRecord {
    pub record: RecordId,
    pub label: String,
    pub content: String,
}

impl State {
    /// A claim as a refusal shows it, its links under the names they wear now.
    pub(super) fn shown(&self, record: &RecordId) -> Option<memory::Fact> {
        let mut fact = self.fact(record)?;
        memory::mention::serve_read(self, [&mut fact]);
        Some(fact)
    }

    /// **The live records of a thing**, in the order of their labels: the active
    /// claims homed on it that take a slot under a record ceiling. The review
    /// mark and a record jojobot wrote about an act of its own take none.
    pub fn live_records(&self, home: &ObjectId) -> Vec<HeldRecord> {
        let home = self.survivor(home);
        let mut live: Vec<HeldRecord> = self
            .records
            .iter()
            .filter(|(record, held)| {
                held.claim.status == FactStatus::Active
                    && self.survivor(&held.claim.home) == home
                    && !self.writes_a_key(
                        home,
                        record,
                        &[review::REVIEW_MARK, memory::capacity::ENGINE_RECORD],
                    )
            })
            .map(|(record, held)| HeldRecord {
                record: record.clone(),
                label: held.claim.label.clone(),
                content: held.claim.content.clone(),
            })
            .collect();
        live.sort_by(|a, b| memory::claim_label_order(&a.label, &b.label));
        live
    }

    /// **When a claim was last touched**: the newest moment the store took in a
    /// write of the claim, of any kind: its creation, a revision or a field.
    /// A claim with no recorded write moment is never quiet.
    pub fn last_touched(&self, record: &RecordId) -> Option<jiff::Timestamp> {
        self.streams
            .values()
            .flatten()
            .filter(|write| &write.record == record)
            .filter_map(|write| write.written_at)
            .chain(self.records.get(record).and_then(|held| held.written_at))
            .max()
    }

    /// Whether the record wrote any of the keys on the thing.
    fn writes_a_key(&self, home: &ObjectId, record: &RecordId, keys: &[&str]) -> bool {
        self.streams.iter().any(|((subject, key), stream)| {
            subject == home
                && keys.contains(&key.0.as_str())
                && stream.iter().any(|write| &write.record == record)
        })
    }

    /// **The starred rules of a bot, oldest first**: the order a boot seats them in.
    pub fn starred_rules(&self, bot: &ObjectId) -> Vec<RecordId> {
        let mut starred: Vec<(&RecordId, memory::Fact)> = self
            .records_homed_on(bot)
            .into_iter()
            .filter(|record| self.has_served_address(record))
            // Only a record that wrote the key can be starred, so only that one is served whole.
            .filter(|record| {
                let written = self.streams_written_by(record);
                written.iter().any(|(_, key)| key.0 == "starred")
            })
            .filter_map(|record| Some((record, self.fact(record)?)))
            .filter(|(_, rule)| review::is_rule(rule) && seats::is_starred(&rule.fields))
            .collect();
        starred.sort_by(|(_, a), (_, b)| seats::by_age(a, b));
        starred.into_iter().map(|(id, _)| id.clone()).collect()
    }
}

#[cfg(test)]
mod tests;
