//! **Making a thing, naming it anew, and the box of a bot**, in the turn a call decides.

use super::*;
use crate::log::claims::entity_write::{
    ArchiveRequest, entity_named, prepare_add_entity, prepare_archive, prepare_overlay_edit,
    prepare_restore, prepare_update_entity, written_about,
};
use crate::log::claims::writes_handle::handle_of_revision;
use crate::log::claims::{RenameRequest, prepare_rename};
use crate::log::mail::{BoxId, MailEvent, Party, prepare_create, prepare_repoint};
use crate::mailbox::{self, Mailbox, MailboxName, OwnerLookup};
use crate::memory::restore_history::RestoreHistory;
use crate::memory::{self, Archived, Entity, EntityPatch, Fact, NewEntity, guard};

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
        let (events, mut was) = prepare_restore(&self.now, id.as_str(), &self.by)?;
        let handle = handle_of_revision(&self.now, &events)?;
        self.admit(events);
        let run = self.run.as_ref().map(|run| run.0.clone());
        let claim = history.map(|history| history.claim(&handle, &was, run.as_deref()));
        let record = claim.map(|claim| self.note_as_said(claim)).transpose()?;
        let fact = record.map(|record| self.fact(&record)).transpose()?;
        was.reason = mention::rendered_reason_in(&self.now, &was.reason)?;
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

    /// **The box a bot has**, named for it: the bot and its box are one save.
    pub fn open_box(&mut self, bot: &EntityId) -> Result<MailboxName, MemoryError> {
        let refused = |why: &dyn std::fmt::Display| {
            MemoryError::InvalidEntity(format!("the box of {bot} cannot be opened: {why}"))
        };
        let name = MailboxName::named_for(bot);
        let owner = self.party(bot)?;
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
        self.files(made.events);
        Ok(name)
    }

    /// **A handle renamed**, with the claim that keeps the reason for a name that resembles
    /// another.
    pub fn rename(&mut self, request: &RenameRequest) -> Result<Entity, MemoryError> {
        let to = &request.to;
        let events = prepare_rename(&self.now, &self.now.declared_types(), request)?;
        self.admit(events);
        let lifted = memory::Override::new(request.token.as_deref(), request.reason.as_deref());
        if let Some(reason) = lifted.kept_reason() {
            let held = Reads::fields_from(&self.now, to)?;
            let held = held.get(guard::TOLD_APART_BY).map(String::as_str);
            let name = entity_named(&self.now, to.as_str())?.name;
            let run = self.run.as_ref().map(|run| run.0.as_str());
            let kept = memory::rename_reason::claim(to, &name, held, reason, request.day, run);
            // A name in the reason is no name of the rename's own.
            self.note(kept).map_err(|refused| match refused {
                MemoryError::Blocked { attempted, .. } => MemoryError::InvalidFact(format!(
                    "the reason names '{attempted}', and nothing is known by that name"
                )),
                refused => refused,
            })?;
        }
        entity_named(&self.now, to.as_str())
    }

    /// Every box, each with the handle its owner wears.
    pub fn boxes(&self) -> Vec<Mailbox> {
        crate::log::mail::list_mailboxes(self.before.mail, &self.now)
    }

    /// **The box of a thing takes the name its handle gives**, in the save that renames it. A
    /// thing with no box changes nothing.
    pub fn move_box(&mut self, owner: &EntityId) -> Result<Option<MailboxName>, MemoryError> {
        let party = self.party(owner)?;
        let moved = prepare_repoint(self.before.mail, &self.now, &party, &party);
        let moved = moved.map_err(|error| {
            MemoryError::InvalidEntity(format!("the box of {owner} cannot follow: {error}"))
        })?;
        self.files(moved.events);
        Ok(moved.answer.map(|held| held.name))
    }

    fn party(&self, handle: &EntityId) -> Result<Party, MemoryError> {
        let id = self.now.resolve(handle.as_str()).cloned();
        let id = id.ok_or_else(|| MemoryError::Store(format!("{handle} is not held")))?;
        Ok(Party {
            id,
            handle: handle.clone(),
        })
    }

    fn files(&mut self, events: Vec<MailEvent>) {
        let filed = events.into_iter().map(|one| Member::Mail(self.said(one)));
        let filed: Vec<_> = filed.collect();
        self.change.beside.extend(filed);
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
