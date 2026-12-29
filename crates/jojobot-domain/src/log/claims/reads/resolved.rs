//! **What a spelling answers to**, read from the State alone: a thing by the handle it wears now,
//! one it wore, or its number under a collection; a claim by such a name and a label.

use super::super::State;
use super::super::prepare::numbering;
use crate::log::{ObjectId, RecordId};
use crate::memory::numbered::numbered_handle;
use crate::memory::{Entity, EntityId, EntityKind, FactAddress, MemoryError, filter::Test, guard};

#[cfg(any(test, feature = "testing"))]
mod testing;

impl State {
    /// **The thing a spelling names, folded into another or not.** The object is the permanent id,
    /// so it stays the same when the thing is renamed.
    pub(in crate::log::claims) fn named(&self, spelling: &EntityId) -> Option<&ObjectId> {
        self.wearer_of(&spelling.0)
            .or_else(|| self.member_numbered(spelling))
    }

    /// [`State::named`], with the handle it wears itself.
    pub fn thing_named(&self, spelling: &EntityId) -> Option<(ObjectId, EntityId)> {
        let object = self.named(spelling)?;
        Some((object.clone(), self.handle_worn_by(object)))
    }

    /// **The thing a spelling answers to**: one folded into another is served by its survivor.
    /// `None` for a spelling nothing answers to.
    pub fn resolved_entity(&self, spelling: &EntityId) -> Option<Entity> {
        self.row_worn_by(self.resolved_object(spelling)?)
    }

    pub(in crate::log::claims) fn resolved_object(&self, spelling: &EntityId) -> Option<&ObjectId> {
        let object = self.survivor(self.named(spelling)?);
        self.objects.get(object)?;
        self.own_handle_of(object)?.kind()?;
        Some(object)
    }

    /// **The thing that holds the instance's settings.** It is found through a handle the record
    /// wore and through a merge, so a log that renamed or folded it still answers.
    pub(in crate::log::claims) fn settings_record(&self) -> Option<&ObjectId> {
        self.resolved_object(&EntityId(crate::memory::INSTANCE_RECORD.into()))
    }

    /// **The member a number under a collection names**, the collection read by the
    /// same walk, so a nested address and a collection that was renamed both name
    /// it. `None` for a spelling that is no number, a collection that numbers no
    /// members, and a number nobody holds.
    pub(in crate::log::claims) fn member_numbered(&self, spelling: &EntityId) -> Option<&ObjectId> {
        let (collection, number) = numbered_handle(spelling)?;
        let object = self.resolved_object(&collection)?;
        self.numbered_member(object, &self.numbers_by(object)?, number)
    }

    /// **The thing a claim's address stands on and its label there.** Each merge that lists the
    /// claim moves both. One that left it unlisted left the claim where it was, whatever claim of
    /// the survivor wears the label.
    pub(super) fn standing_at<'a>(
        &'a self,
        address: &'a FactAddress,
    ) -> Option<(&'a ObjectId, &'a str)> {
        let (mut home, mut label) = (self.named(&address.home)?, address.local.as_str());
        let moved = |home: &ObjectId, label: &str| {
            let merges = self.merge_log.iter().rev();
            merges
                .filter(|merge| merge.folded == *home)
                .find_map(|merge| {
                    let moved = merge.relabelled.iter().find(|(was, _)| was == label);
                    moved.map(|(_, now)| (&merge.survivor, now.as_str()))
                })
        };
        // Damage can make two merges name each other's labels, so a walk takes no more steps
        // than there are merges.
        for _ in &self.merge_log {
            let Some(next) = moved(home, label) else {
                break;
            };
            (home, label) = next;
        }
        Some((home, label))
    }

    /// **The claim an address names.**
    pub(in crate::log::claims) fn record_named(&self, address: &FactAddress) -> Option<&RecordId> {
        let (home, label) = self.standing_at(address)?;
        self.record_at(home, label)
    }

    /// The claim filed on this very object under a label.
    pub(super) fn record_at(&self, home: &ObjectId, label: &str) -> Option<&RecordId> {
        let own = |record: &&RecordId| {
            self.records.get(*record).is_some_and(|held| {
                let claim = &held.claim;
                claim.home == *home && claim.label == label && !held.history.is_empty()
            })
        };
        // The index keeps one slot for a label, and a claim that a merge left on a folded thing
        // can hold it.
        let slot = self.labelled(home, label).filter(own);
        slot.or_else(|| self.records_homed_on(home).into_iter().find(own))
    }

    /// **The miss a read of a spelling nothing answers to gets**: the handle asked, with what it
    /// nearly was.
    pub fn unknown_entity(&self, asked: &EntityId) -> MemoryError {
        MemoryError::UnknownEntity {
            attempted: asked.to_string(),
            nearest: self.nearest_in(asked, &self.listing(None)),
        }
    }

    /// What a handle nothing answers to nearly was. A number under a collection that numbers its
    /// members offers the held numbers nearest to it; any other offers the near-miss screen over every thing
    /// listed.
    pub(super) fn nearest_in(
        &self,
        asked: &EntityId,
        entities: &[Entity],
    ) -> Vec<guard::EntityMatch> {
        let numbers = || {
            let (collection, asked_number) = numbered_handle(asked)?;
            let root = self.resolved_object(&collection)?;
            let scope = numbering::collection(self, root, &self.numbers_by(root)?);
            let current = self.own_handle_of(root)?;
            let next = scope.next();
            let mut held: Vec<u64> = scope.held().collect();
            held.sort_by_key(|held| (held.abs_diff(asked_number), *held));
            held.truncate(guard::NEAREST_NUMBERS);
            held.sort_unstable();
            let offer = |number| {
                let handle = self.own_handle_of(&scope.holder_of(number)?.thing)?;
                let member = entities.iter().find(|entity| entity.id == handle)?;
                Some(guard::EntityMatch {
                    handle: EntityId(format!("{current}/{number}")),
                    kind: member.kind,
                    name: member.name.clone(),
                    source: member.source.clone(),
                    reason: guard::MatchReason::HeldNumber(next),
                    told_apart_by: None,
                })
            };
            Some(held.into_iter().filter_map(offer).collect::<Vec<_>>())
        };
        numbers()
            .filter(|held| !held.is_empty())
            .unwrap_or_else(|| guard::screen(asked, &[], entities))
    }

    /// [`State::unknown_entity`], where the number of a card offers the work that holds it first.
    pub(crate) fn recall_miss(&self, asked: &EntityId) -> MemoryError {
        let mut error = self.unknown_entity(asked);
        let (Some(number), MemoryError::UnknownEntity { nearest, .. }) =
            (guard::card_number(asked), &mut error)
        else {
            return error;
        };
        let number = Test::Equals(number.to_string());
        let held = self.keys_holding("card", &number, Some(EntityKind::WORK));
        nearest.retain(|candidate| !held.contains(&candidate.handle));
        let cards = held.iter().filter_map(|handle| self.entity(handle));
        let cards = cards.map(|card| guard::EntityMatch {
            handle: card.id,
            kind: card.kind,
            name: card.name,
            source: card.source,
            reason: guard::MatchReason::CardNumber,
            told_apart_by: None,
        });
        nearest.splice(0..0, cards);
        error
    }
}
