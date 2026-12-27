//! **Making a thing, naming it anew, and the box of a bot**, in the turn a call decides.

use super::*;
use crate::log::claims::entity_write::{
    ArchiveRequest, entity_named, prepare_add_entity, prepare_archive, prepare_overlay_edit,
    prepare_restore, prepare_update_entity, written_about,
};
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

    /// **A thing put away**: every claim on it stays, and it leaves the listings. Answers the
    /// thing as a reader is served it.
    pub fn archive(&mut self, id: &EntityId, reason: &str) -> Result<Entity, MemoryError> {
        memory::validate_write_subject_in(&self.now.kind_set(), id)?;
        let reason = mention::prepared_reason(&self.now, Some(reason), false)?;
        let request = ArchiveRequest {
            handle: id.to_string(),
            reason: reason.unwrap_or_default(),
            actor: self.by.clone(),
        };
        let events = prepare_archive(&self.now, &request, self.at)?;
        let handle = handle_of_revision(&self.now, &events)?;
        self.admit(events);
        let mut archived = entity_named(&self.now, handle.as_str())?;
        if let Some(held) = &mut archived.archived {
            held.reason = mention::rendered_reason_in(&self.now, &held.reason)?;
        }
        Ok(archived)
    }

    /// **A thing brought back**, with a dated claim of what it was put away for when `history`
    /// words one. Answers the thing and the archive it lifted.
    pub fn restore(
        &mut self,
        id: &EntityId,
        history: Option<&RestoreHistory>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        memory::validate_write_subject_in(&self.now.kind_set(), id)?;
        let history = history.cloned();
        let (events, was) = prepare_restore(&self.now, id.as_str(), &self.by)?;
        let handle = handle_of_revision(&self.now, &events)?;
        self.admit(events);
        let run = self.run.as_ref().map(|run| run.0.clone());
        let claim = history.map(|history| history.claim(&handle, &was, run.as_deref()));
        let record = claim.map(|claim| self.note_as_said(claim)).transpose()?;
        let fact = record.map(|record| self.fact(&record)).transpose()?;
        Ok((entity_named(&self.now, handle.as_str())?, was, fact))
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
