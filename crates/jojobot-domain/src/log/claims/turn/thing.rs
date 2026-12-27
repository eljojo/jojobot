//! **Making a thing, naming it anew, and the box of a bot**, in the turn a call decides.

use super::*;
use crate::log::claims::entity_write::{
    prepare_add_entity, prepare_overlay_edit, prepare_update_entity, written_about,
};
use crate::log::mail::{BoxId, Party, prepare_create};
use crate::mailbox::{self, MailboxName, OwnerLookup};
use crate::memory::{Entity, EntityPatch, NewEntity, guard};

/// How many draws a new key may take before the write gives up.
const KEY_ATTEMPTS: usize = 64;

impl Turn<'_> {
    /// **A thing made**, under a key nothing holds.
    pub fn make(&mut self, new: &NewEntity) -> Result<Entity, MemoryError> {
        let mut drawn = (0..KEY_ATTEMPTS).map(|_| ObjectId((self.draw)()));
        let free = drawn.find(|key| !self.now.holds_object(key));
        let key =
            free.ok_or_else(|| MemoryError::Store("no free entity key could be drawn".into()))?;
        let (events, entity) = prepare_add_entity(&self.now, new, &key)?;
        let was = self.now.clone();
        self.admit(events);
        self.fits(&was, &entity.id)?;
        Ok(entity)
    }

    /// **A thing made over a resemblance**, for `why`: the maker knows it is another thing. A
    /// handle that is taken stays refused.
    pub fn insist(&mut self, new: &NewEntity, why: &str) -> Result<Entity, MemoryError> {
        self.make(new).or_else(|refused| match refused {
            MemoryError::Blocked {
                attempted,
                candidates,
            } if attempted == new.id => self.make(&NewEntity {
                override_token: Some(guard::override_token(&attempted, &candidates)),
                override_reason: Some(why.to_string()),
                ..new.clone()
            }),
            refused => Err(refused),
        })
    }

    /// **What a thing is called and where it came from, changed.** On a record the build supplies
    /// the operator's name and aliases are a claim laid over it (rule 508).
    pub fn relabel(
        &mut self,
        handle: &EntityId,
        patch: &EntityPatch,
    ) -> Result<Entity, MemoryError> {
        let was = self.now.clone();
        let entity = match prepare_overlay_edit(&was, handle.as_str(), patch)? {
            Some(edit) => {
                let day = self.at.to_zoned(jiff::tz::TimeZone::UTC).date();
                let words = format!("Set the {} of this record.", edit.what);
                self.supply(NewFact {
                    sets: edit.fields.keys().cloned().collect(),
                    fields: edit.fields,
                    ..NewFact::about(handle.clone(), words, day)
                })?;
                edit.after
            }
            None => {
                let (events, entity) =
                    prepare_update_entity(&was, handle.as_str(), patch, &self.by)?;
                self.admit(events);
                entity
            }
        };
        self.fits(&was, &entity.id)?;
        Ok(entity)
    }

    /// The thing that wears `handle`, for a write about it.
    pub fn thing(&self, handle: &EntityId) -> Result<Entity, MemoryError> {
        written_about(&self.now, handle, &self.by)
    }

    /// The first claim of a thing this change made.
    pub fn first_of_the_made(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        self.made_here(&fact.subject)?;
        self.first(fact)
    }

    /// The engine's own record on a thing this change made.
    pub fn note_on_the_made(&mut self, fact: NewFact) -> Result<RecordId, MemoryError> {
        self.made_here(&fact.subject)?;
        self.note(fact)
    }

    /// The writes above judge less than a capture does, so they reach only a thing that was not
    /// there before this change.
    fn made_here(&self, thing: &EntityId) -> Result<(), MemoryError> {
        match self.before.claims.resolve(thing.as_str()) {
            None => Ok(()),
            Some(_) => Err(MemoryError::InvalidFact(format!(
                "{thing} was there before this write, so the claim is captured like any other"
            ))),
        }
    }

    /// **The box a bot has**, named for it: the bot and its box are one save.
    pub fn open_box(&mut self, bot: &EntityId) -> Result<MailboxName, MemoryError> {
        let refused = |why: &dyn std::fmt::Display| {
            MemoryError::InvalidEntity(format!("the box of {bot} cannot be opened: {why}"))
        };
        let name = MailboxName::named_for(bot);
        let owner = self.now.resolve(bot.as_str()).cloned();
        let owner = owner.ok_or_else(|| MemoryError::Store(format!("{bot} is not held")))?;
        let owner = Party {
            id: owner,
            handle: bot.clone(),
        };
        let made = prepare_create(
            self.before.mail,
            &self.now.kind_set(),
            &name,
            &owner,
            &OwnerLookup::Known,
            None,
            BoxId(crate::handle::draw(16)),
        );
        let made = made.map_err(|error| refused(&error))?;
        if !matches!(made.answer, mailbox::Guarded::Written(_)) {
            return Err(refused(&format!("a box named '{name}' is there already")));
        }
        let opened = made
            .events
            .into_iter()
            .map(|opened| Member::Mail(self.said(opened)));
        let opened: Vec<_> = opened.collect();
        self.change.beside.extend(opened);
        Ok(name)
    }

    /// **A read can carry the thing's own row whole**, or the row is no bigger than it was.
    pub(in crate::log::claims) fn fits(
        &self,
        was: &State,
        thing: &EntityId,
    ) -> Result<(), MemoryError> {
        let row = |state| (self.job.size)(state, thing, None).map(|row| (row.size, row.room));
        let Some((size, room)) = row(&self.now).filter(|(size, room)| size > room) else {
            return Ok(());
        };
        if row(was).is_some_and(|(was, _)| size <= was) {
            return Ok(());
        }
        Err(MemoryError::ThingTooLarge {
            subject: thing.to_string(),
            size,
            room,
        })
    }
}
