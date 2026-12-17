//! **What a spelling answers to, and who wrote into a thread**, read from the State
//! alone. A read names a thing by the handle it wears now, one it wore, or a
//! number held under a collection; the State answers all three the way the port's
//! `resolve_handle` does.

use std::collections::BTreeMap;

use super::super::State;
use crate::log::ObjectId;
use crate::memory::numbered::{nearest_numbers, numbered_handle};
use crate::memory::{Entity, EntityId, EntityKind, MemoryError, MergeEvent, guard};

impl State {
    /// **The thing a spelling answers to**: the handle it wears now, else one it
    /// wore, else `<collection>/<N>` read through the collection by the same walk.
    /// `None` for a spelling nothing answers to, and for a thing folded into
    /// another, which its survivor serves.
    pub fn resolved_entity(&self, spelling: &EntityId) -> Option<Entity> {
        self.entity(&self.handle_of(self.resolved_object(spelling)?)?)
    }

    pub(in crate::log::claims) fn resolved_object(&self, spelling: &EntityId) -> Option<&ObjectId> {
        let object = self
            .canonical_handle(&spelling.0)
            .and_then(|handle| self.resolve(&handle.0))
            .or_else(|| self.member_numbered(spelling))?;
        let object = self.survivor(object);
        self.objects.get(object)?;
        self.own_handle_of(object)?.kind()?;
        Some(object)
    }

    /// **The member a number under a collection names**, the collection read by the
    /// same walk, so a nested address and a collection that was renamed both name
    /// it. `None` for a spelling that is no number, a collection that numbers no
    /// members, and a number nobody holds.
    pub(in crate::log::claims) fn member_numbered(&self, spelling: &EntityId) -> Option<&ObjectId> {
        let (outer, number) = numbered_handle(spelling)?;
        let container = self.resolved_entity(&outer)?;
        let object = self.resolve(&container.id.0)?;
        let key = self.numbers_by(object)?;
        self.numbered_member(object, &key, number)
    }

    /// **The merges that folded a thing or folded something into it**, the thing
    /// a spelling names: the handle a thing wore, folded or not, one it wore
    /// before a rename, or a number under a collection. None for a spelling
    /// nothing answers to.
    pub fn merge_events_of(&self, spelling: &EntityId) -> Vec<MergeEvent> {
        let wanted = self
            .addresses
            .get(&spelling.0)
            .and_then(|own| self.own_handle_of(own))
            .or_else(|| self.canonical_handle(&spelling.0))
            .or_else(|| self.resolved_entity(spelling).map(|found| found.id));
        wanted
            .map(|handle| self.merge_events(Some(&handle)))
            .unwrap_or_default()
    }

    /// **The handle the object a spelling names wore itself**, folded or not: a
    /// spelling it answers to, one it gave up, or a number under a collection. A
    /// spelling it gave up is **not** followed to a survivor, so a claim asked for by
    /// the handle of a thing merged away is found where the merge moves claims from.
    /// `None` for a spelling nothing answers to.
    pub fn own_handle_named(&self, spelling: &EntityId) -> Option<EntityId> {
        self.thing_named(spelling).map(|(_, handle)| handle)
    }

    /// **The object a spelling names and the handle it wears itself**, by the walk
    /// [`Self::own_handle_named`] describes. The object is the permanent id, so it
    /// stays the same when the thing is renamed.
    pub fn thing_named(&self, spelling: &EntityId) -> Option<(ObjectId, EntityId)> {
        let object = self
            .wearer_of(&spelling.0)
            .or_else(|| self.member_numbered(spelling))?;
        let handle = self
            .own_handle_of(object)
            .or_else(|| self.handle_of(object))?;
        Some((object.clone(), handle))
    }

    /// The stored row named by a spelling, before following a merge. A rename
    /// still names the same row; a folded row keeps its own page and history.
    pub fn stored_object_named(&self, spelling: &EntityId) -> Option<&ObjectId> {
        self.addresses
            .get(&spelling.0)
            .or_else(|| self.retired_addresses.get(&spelling.0))
            .or_else(|| self.resolve(&spelling.0))
    }

    /// **The miss a read of a spelling nothing answers to gets**, as the store
    /// gives it: the handle asked, with what it nearly was. A numbered handle
    /// whose collection numbers its members offers the numbers the collection
    /// holds, read from the fields of the collection and what stands under it and
    /// of no other thing; any other offers the near-miss screen over every thing
    /// listed.
    pub fn unknown_entity(&self, asked: &EntityId) -> MemoryError {
        MemoryError::UnknownEntity {
            attempted: asked.to_string(),
            nearest: self.nearest_in(asked, &self.listing()),
        }
    }

    pub(super) fn nearest_in(
        &self,
        asked: &EntityId,
        entities: &[Entity],
    ) -> Vec<guard::EntityMatch> {
        numbered_handle(asked)
            .and_then(|(collection, number)| {
                let root = self.resolve(&self.resolved_entity(&collection)?.id.0)?;
                let declared = self.declared_types_shared();
                let below = self.members_below(root);
                let fields: BTreeMap<EntityId, BTreeMap<String, String>> = std::iter::once(root)
                    .chain(below.iter())
                    .filter_map(|object| Some((self.own_handle_of(object)?, object)))
                    .map(|(handle, object)| (handle, self.fields_served(object, &declared)))
                    .collect();
                nearest_numbers(
                    &EntityId(format!("{}/{number}", self.own_handle_of(root)?)),
                    entities,
                    &fields,
                )
            })
            .filter(|held| !held.is_empty())
            .unwrap_or_else(|| guard::screen(asked, &[], entities))
    }

    /// Recall's numbered-card offers and their rows, at this State position.
    pub(crate) fn recall_miss(&self, asked: &EntityId) -> MemoryError {
        let Some(number) = guard::card_number(asked) else {
            return self.unknown_entity(asked);
        };
        // A card lookup reads the work pool; damage there cannot mean no holder.
        let damaged = self.declined_among(Some(EntityKind::WORK));
        if !damaged.is_empty() {
            return super::super::reads_handle::damage_among(damaged);
        }
        let mut error = self.unknown_entity(asked);
        if let MemoryError::UnknownEntity { nearest, .. } = &mut error {
            let held = self.keys_holding(
                "card",
                &crate::memory::filter::Test::Equals(number.to_string()),
                Some(EntityKind::WORK),
            );
            let mut cards: Vec<_> = held
                .iter()
                .filter_map(|handle| {
                    let entity = self.entity(handle)?;
                    Some(guard::EntityMatch {
                        handle: entity.id,
                        kind: entity.kind,
                        name: entity.name,
                        source: entity.source,
                        reason: guard::MatchReason::CardNumber,
                        told_apart_by: None,
                    })
                })
                .collect();
            nearest.retain(|candidate| !held.contains(&candidate.handle));
            cards.append(nearest);
            *nearest = cards;
        }
        error
    }

    /// **The bots that wrote a thought into a thread**, each once, in the order
    /// the store keeps the bots' rows: by the key each is filed under, its badge or
    /// its handle when it has none. An archived bot writes nothing. A thread
    /// nothing answers to, and one folded into another, have none. Read from the
    /// claims each bot holds, in place: no document is built, and nothing for a
    /// thing that is no bot.
    pub fn thought_writers(&self, thread: &EntityId) -> Vec<EntityId> {
        let folded = self
            .addresses
            .get(&thread.0)
            .is_some_and(|own| self.redirects.contains_key(own));
        let Some(thread) = self.resolved_entity(thread).filter(|_| !folded) else {
            return Vec::new();
        };
        let Some(thread_object) = self
            .resolve(&thread.id.0)
            .map(|object| self.survivor(object))
        else {
            return Vec::new();
        };
        let mut bots: Vec<(&str, &ObjectId, &str)> = self
            .browse(Some(EntityKind::BOT))
            .map(|(object, handle)| {
                let filed_under = self
                    .objects
                    .get(object)
                    .and_then(|body| body.metadata.get("badge"))
                    .map_or(handle, String::as_str);
                (filed_under, object, handle)
            })
            .collect();
        bots.sort_by(|a, b| a.0.cmp(b.0));
        let mut writers: Vec<EntityId> = Vec::new();
        for (_, bot, handle) in bots {
            let home = EntityId(handle.to_string());
            let wrote = self.records_homed_on(bot).into_iter().any(|record| {
                let Some(held) = self.records.get(record) else {
                    return false;
                };
                let claim = &held.claim;
                let draws_at_the_thread = claim.home == *bot
                    && claim.edge.as_ref().is_some_and(|(shape, target)| {
                        shape == "connection" && self.survivor(target) == thread_object
                    });
                // A thought another bot filed on this bot's record is not this
                // bot's own: the first writer says whose it is.
                draws_at_the_thread
                    && !match &held.first_writer {
                        Some(crate::actor::Actor::Bot(writer)) => {
                            crate::memory::authorship::another_bots_claim(
                                &home,
                                Some(writer),
                                |named| {
                                    self.survivor(&ObjectId(named.0.clone())) == bot
                                        || self
                                            .resolve(&named.0)
                                            .is_some_and(|object| self.survivor(object) == bot)
                                },
                            )
                        }
                        _ => false,
                    }
            });
            if wrote && !writers.contains(&home) {
                writers.push(home);
            }
        }
        writers
    }
}
