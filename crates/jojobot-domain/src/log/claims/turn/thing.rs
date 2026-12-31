//! **Making a thing, naming it anew, and the box of a bot**, in the turn a call decides.

use super::*;
use crate::log::claims::entity_write::{
    ArchiveRequest, entity_named, prepare_add_entity, prepare_archive, prepare_overlay_edit,
    prepare_restore, prepare_update_entity, written_about,
};
use crate::log::claims::import::record_id;
use crate::log::claims::writes_handle::handle_of_revision;
use crate::log::claims::{
    MergeRequest, RenameRequest, merge_staged_events, prepare_merge, prepare_rename,
};
use crate::memory::restore_history::RestoreHistory;
use crate::memory::{self, Archived, Entity, EntityPatch, Fact, Merge, NewEntity, guard};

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
                let said = FactPatch {
                    sets: edit.fields.keys().cloned().collect(),
                    fields: edit.fields,
                    ..FactPatch::about(words, day)
                };
                self.new_claim(Voice::Supply, handle, said)?;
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
            held.reason = mention::rendered_reason_in(&self.now, &held.reason);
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
        let claim = history.map(|history| history.claim(&was));
        let record = claim.map(|claim| self.new_claim(Voice::AsSaid, &handle, claim));
        let record = record.transpose()?;
        let fact = record.map(|record| self.fact(&record)).transpose()?;
        Ok((entity_named(&self.now, handle.as_str())?, was, fact))
    }

    /// The thing that wears `handle`, for a write about it.
    pub fn thing(&self, handle: &EntityId) -> Result<Entity, MemoryError> {
        written_about(&self.now, handle, &self.by)
    }

    /// **Claims that land together fit their thing together, or none lands.** The reserve takes one
    /// claim into an exactly full thing.
    pub fn has_room_for(
        &self,
        thing: &EntityId,
        adding: usize,
        borrow: bool,
    ) -> Result<(), MemoryError> {
        let object = self.now.resolve(thing.as_str());
        let Some(room) = object.and_then(|object| self.now.claim_room(object)) else {
            return Ok(());
        };
        let live = room.live.len();
        if live + adding <= room.limit || borrow && adding == 1 && live == room.limit {
            return Ok(());
        }
        let held = self.now.all_shown(&room.live);
        Err(memory::capacity::past_its_ceiling(thing, &room, held, adding, false).into())
    }

    /// The first claim of a thing this change made.
    pub fn first_of_the_made(
        &mut self,
        thing: &EntityId,
        said: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        self.made_here(thing)?;
        self.new_claim(Voice::First, thing, said)
    }

    /// The engine's own record on a thing this change made.
    pub fn note_on_the_made(
        &mut self,
        thing: &EntityId,
        said: FactPatch,
    ) -> Result<RecordId, MemoryError> {
        self.made_here(thing)?;
        self.new_claim(Voice::Engine, thing, said)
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

    /// **A handle renamed**, with the claim that keeps the reason for a name that resembles
    /// another.
    pub fn rename(&mut self, request: &RenameRequest) -> Result<Entity, MemoryError> {
        let to = &request.to;
        let events = prepare_rename(&self.now, request)?;
        self.admit(events);
        let lifted = memory::Override::new(request.token.as_deref(), request.reason.as_deref());
        if let Some(reason) = lifted.kept_reason() {
            let held = self.now.fields_of(to)?;
            let held = held.get(guard::TOLD_APART_BY).map(String::as_str);
            let name = entity_named(&self.now, to.as_str())?.name;
            let kept = memory::rename_reason::claim(&name, held, reason, request.day);
            // A name in the reason is no name of the rename's own.
            self.new_claim(Voice::Engine, to, kept)
                .map_err(|refused| match refused {
                    MemoryError::Blocked { attempted, .. } => MemoryError::InvalidFact(format!(
                        "the reason names '{attempted}', and nothing is known by that name"
                    )),
                    refused => refused,
                })?;
        }
        entity_named(&self.now, to.as_str())
    }

    /// **A duplicate folded into the thing it duplicates**, with the dated account of it.
    pub fn merge(&mut self, request: &MergeRequest) -> Result<Merge, MemoryError> {
        let was = self.now.clone();
        let request = &MergeRequest {
            reason: mention::prepared_reason(&was, request.reason.as_deref(), true)?,
            ..request.clone()
        };
        let plan = prepare_merge(&was, &was.declared_types(), request)?;
        let mut events = merge_staged_events(&was, &plan, request, self.at)?;
        let (survivor, rehomed) = (plan.survivor, plan.moves.len());
        events.push(ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: survivor.clone(),
            records: plan.records,
            writes: plan.writes,
        });
        self.numbered(|turn| {
            turn.admit(events);
            Ok(())
        })?;
        let merged = Merge {
            survivor: entity_named(&self.now, self.now.called(&survivor).as_str())?,
            folded: request.folded.clone(),
            record: self.fact(&record_id(&survivor, &plan.account.0))?,
            rehomed,
        };
        self.fits(&was, &merged.survivor.id)?;
        fits_an_answer(self.job.size.as_ref(), &self.now, &merged.record, None)?;
        Ok(merged)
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
        Err(super::rules::thing_too_large(thing, size, room))
    }
}
