//! **A rename's admission, decided from the state alone.** [`prepare_rename`]
//! reads a request and the [`State`] and answers with the events the rename
//! writes, or the one refusal it meets. Pure: no store, no clock, and the state is
//! not changed.
//!
//! **A new handle writes three events**, however many records name the thing.
//! A move to another parent under the same handle revises only the object's row.
//! Everything that points at the thing holds its permanent id, and a read serves
//! the handle it wears now, so no claim, field or document is rewritten.
//!
//! The context guards run first. The entity then faces the store's checks:
//! the handle named, a forwarding row, a rename to itself, the new spelling,
//! the name and parent screens, a missing badge, the ceiling of a retyped kind,
//! and the numbering of the collections a move leaves and joins.

use jiff::civil::Date;

use super::super::{ClaimEvent, ObjectId, Room, State};
use super::{candidates, numbering};
use crate::memory::guard::{self, Decision};
use crate::memory::types::DeclaredType;
use crate::memory::{self, Entity, EntityId, MemoryError, capacity};

/// **One rename, as the caller asks it.** Every name is a spelling the caller
/// typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRequest {
    /// The bot that asks, when one does.
    pub caller: Option<EntityId>,
    pub from: EntityId,
    pub to: EntityId,
    /// The new parent, when the call names one.
    pub parent: Option<EntityId>,
    /// The day the old spelling is retired on.
    pub day: Date,
    /// The token a near-miss refusal carried, and the reason that tells the two
    /// things apart.
    pub token: Option<String>,
    pub reason: Option<String>,
}

impl RenameRequest {
    // A number names its member before kind and ownership admission. A direct
    // binding keeps its spelling so a folded source still meets its refusal.
    fn numbered_source(&self, state: &State) -> Option<EntityId> {
        if state.address_object(self.from.as_str()).is_some() {
            return None;
        }
        state
            .member_numbered(&self.from)
            .and_then(|object| state.handle(object))
    }

    /// The admission that precedes the stored entity's own shape and name guards.
    pub fn check_context(
        &self,
        state: &State,
        declared: &[DeclaredType],
    ) -> Result<(), MemoryError> {
        use crate::memory::EntityKind;
        let numbered = self.numbered_source(state);
        let (from, to) = (numbered.as_ref().unwrap_or(&self.from), &self.to);
        if let Some(refused) = crate::voucher::refuses_engine_only_write(from) {
            return Err(refused);
        }
        if let Some(caller) = &self.caller
            && let Some(refused) = super::chart::Chart::new(state, declared, &Default::default())
                .refuses_role_change(
                    from,
                    caller,
                    match self.parent {
                        Some(_) => "move it to another bot",
                        None => "rename or retype it",
                    },
                    false,
                )
        {
            return Err(refused);
        }
        if let Some(refused) = crate::voucher::refuses_engine_only_write(to) {
            return Err(refused);
        }
        let settings = state.settings_record();
        if settings.is_some() && state.resolved_object(from) == settings {
            let now = state.canonical_handle(from.as_str());
            if to != now.as_ref().unwrap_or(from) {
                let say = format!(
                    "'{from}' holds the instance's settings, which are found by its handle, so \
                     it cannot be renamed or retyped"
                );
                return Err(memory::decline("RenameWouldMoveTheSettings", to, say).into());
            }
        }
        if to.kind() != Some(EntityKind::PERSON) && state.is_the_operator(from, declared) {
            let say = format!(
                "'{from}' is the instance's operator, and the operator is a person, so moving it out \
                 of the person kind would leave the instance with none. Rename it within the \
                 person kind, or name another person as operator first"
            );
            return Err(memory::decline("RenameWouldUnseatTheOperator", to, say).into());
        }
        Ok(())
    }
}

impl State {
    /// **Whether `who`, by any name they wear or wore, is the person the instance names as its
    /// operator.**
    pub(in crate::log::claims) fn is_the_operator(
        &self,
        who: &EntityId,
        declared: &[DeclaredType],
    ) -> bool {
        let Some(instance) = self.settings_record() else {
            return false;
        };
        let held = self.fields_served(instance, declared);
        let held = crate::memory::with_manager_served(&held, |stored| {
            self.handle(&ObjectId(stored.to_string()))
                .unwrap_or_else(|| stored.clone())
        });
        let now = self.canonical_handle(who.as_str());
        let now = now.unwrap_or_else(|| who.clone());
        held.get(crate::memory::OPERATOR)
            .is_some_and(|operator| operator.trim() == now.as_str())
    }
}

/// **Decide one rename over the state.**
pub fn prepare_rename(
    state: &State,
    declared: &[DeclaredType],
    request: &RenameRequest,
) -> Result<Vec<ClaimEvent>, MemoryError> {
    let numbered = request.numbered_source(state).map(|from| RenameRequest {
        from,
        ..request.clone()
    });
    let request = numbered.as_ref().unwrap_or(request);
    let (from, to) = (&request.from, &request.to);
    request.check_context(state, declared)?;
    memory::validate_write_subject_in(&state.kind_set(), from)?;
    let Some(object) = state.address_object(&from.0).cloned() else {
        // A spelling a thing gave up is told where the thing went; any other is
        // a name nothing holds.
        return Err(match state.canonical_handle(&from.0) {
            Some(now) => moved(from, &now),
            None => MemoryError::UnknownEntity {
                attempted: from.to_string(),
                nearest: candidates::of(state, &from.0),
            },
        });
    };
    // A record the build supplies is real and has no row of its own to move.
    if state.is_supplied(&object) {
        return Err(memory::supplied_handle(from));
    }
    state.writable(&object)?;
    if state.survivor(&object) != &object {
        let into = state
            .canonical_handle(&from.0)
            .unwrap_or_else(|| from.clone());
        return Err(memory::forwards_to(from, into));
    }
    let Some(entity) = state.entity(from) else {
        let now = state.canonical_handle(&from.0);
        return Err(moved(from, &now.unwrap_or_else(|| from.clone())));
    };
    // An object bound to an app stays in its kind: the app declared it as one.
    if let Some(owner) = state
        .object(&object)
        .and_then(|held| held.bound_to.as_ref())
        && from.kind() != to.kind()
    {
        return Err(MemoryError::InvalidEntity(format!(
            "{from} is bound to the app {owner}, and stays the kind it is"
        )));
    }
    let parent = request.parent.as_ref().map(|spelled| {
        state
            .member_numbered(spelled)
            .and_then(|object| state.handle(object))
            .or_else(|| state.canonical_handle(&spelled.0))
            .unwrap_or_else(|| spelled.clone())
    });
    if from == to && unchanged(state, &entity, parent.as_ref()) {
        let say = format!(
            "'{from}' names no change: give a different handle, or a parent that differs from the \
             one it already has"
        );
        return Err(memory::decline("NothingToRename", from, say).into());
    }
    let effective_parent = parent.clone().or_else(|| entity.parent.clone());
    if from != to {
        memory::validate_minted_slug(to)?;
    }
    memory::validate_entity(
        &state.kind_set(),
        to,
        &entity.name,
        &entity.aliases,
        &entity.source,
        entity.crm.as_deref(),
        effective_parent.as_ref(),
    )?;
    let renamed = Entity {
        id: to.clone(),
        kind: to.kind().expect("validated above"),
        parent: effective_parent,
        ..entity.clone()
    };
    screens(state, request, &renamed, parent.as_ref())?;
    // The row projection cannot leave a former-handle row without its badge.
    if entity.badge.is_none() {
        return Err(MemoryError::Store(format!(
            "{} carries no badge, so its document has no id — every stored \
             record holds one",
            entity.id
        )));
    }
    if renamed.kind != entity.kind {
        retype_fits(state, &object, to, &renamed)?;
    }
    let events = events(state, &object, request, &renamed);
    if let Some(parent) = &parent {
        reparent_numbers(state, &object, parent, &events)?;
    }
    Ok(events)
}

/// **A same-handle call only moves when the parent actually differs**, compared
/// as the things they name, so a former spelling of the parent it already has is
/// no change too.
fn unchanged(state: &State, entity: &Entity, parent: Option<&EntityId>) -> bool {
    let Some(parent) = parent else { return true };
    let named = state.resolve(&parent.0);
    let current = entity.parent.as_ref().and_then(|at| state.resolve(&at.0));
    named.is_some() && named == current
}

/// **The near-miss screens**, with the thing's own row and the rows folded into
/// it left out, or it would collide with its own former name.
fn screens(
    state: &State,
    request: &RenameRequest,
    renamed: &Entity,
    parent: Option<&EntityId>,
) -> Result<(), MemoryError> {
    let known = state.listing(None);
    let own = state.resolve(&request.from.0).into_iter();
    let folded = own.flat_map(|own| state.folded_into(own));
    let earlier_selves: Vec<_> = folded.filter_map(|it| state.own_handle_of(it)).collect();
    let others: Vec<Entity> = known
        .into_iter()
        .filter(|row| row.id != request.from && !earlier_selves.contains(&row.id))
        .collect();
    // A move that keeps its name gives the thing no new name to resemble.
    if request.from != request.to
        && let Decision::Block(candidates) = guard::decide_under(
            &request.to,
            &renamed.labels(),
            renamed.parent.as_ref(),
            &others,
            request.token.as_deref(),
            request.reason.as_deref(),
        )
    {
        return Err(MemoryError::Blocked {
            attempted: request.to.clone(),
            candidates,
        });
    }
    if let Some(parent) = parent
        && let Decision::Block(candidates) = guard::decide_parent(renamed, parent, &others)
    {
        return Err(MemoryError::Blocked {
            attempted: parent.clone(),
            candidates,
        });
    }
    match parent {
        Some(parent) => not_below(state, &request.from, parent),
        None => Ok(()),
    }
}

/// **A thing is not moved under what sits under it.** The two would sit under each other and
/// under nothing else, so no root and no tree would show them. The refusal names every thing
/// on the way up from the parent, because one of those is the move to make first.
fn not_below(state: &State, moved: &EntityId, parent: &EntityId) -> Result<(), MemoryError> {
    let line = state.ancestry(parent).unwrap_or_default();
    let Some(at) = line.iter().position(|above| above == moved) else {
        return Ok(());
    };
    let way = line[at..].iter().rev().map(|it| format!("'{it}'"));
    let say = format!(
        "'{parent}' sits below '{moved}', and a thing is not moved under its own descendant. The \
         way up is {}. First move '{parent}' out from under '{moved}' with rename_entity and a \
         parent outside '{moved}', then send this call again",
        way.collect::<Vec<_>>().join(", ")
    );
    Err(memory::decline("MoveUnderDescendant", moved, say).into())
}

/// **Not gone, it moved**: the caller's evidence is real and out of date (rules 261, 262).
fn moved(from: &EntityId, now: &EntityId) -> MemoryError {
    let say = format!("'{from}' was renamed to '{now}': send the call again with '{now}'");
    memory::decline("HandleMoved", from, say).into()
}

/// **A retype faces the ceiling of the kind it becomes.**
fn retype_fits(
    state: &State,
    object: &ObjectId,
    to: &EntityId,
    renamed: &Entity,
) -> Result<(), MemoryError> {
    let room = state.claim_room_as(object, Some(renamed.kind));
    match room.filter(Room::over) {
        Some(room) => {
            let held = state.all_shown(&room.live);
            Err(capacity::past_its_ceiling(to, &room, held, 0, false).into())
        }
        None => Ok(()),
    }
}

/// **A move faces the numbering of the collections it leaves and joins**: the
/// thing and everything under it, against the collections above them and those
/// at or above the new parent.
fn reparent_numbers(
    state: &State,
    object: &ObjectId,
    parent: &EntityId,
    events: &[ClaimEvent],
) -> Result<(), MemoryError> {
    let mut scopes = state.numbering_scopes(object);
    if let Some(parent) = state.resolve(&parent.0) {
        let own = state.numbers_by(parent).map(|key| (parent.clone(), key));
        for scope in own.into_iter().chain(state.numbering_scopes(parent)) {
            if !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
    }
    if scopes.is_empty() {
        return Ok(());
    }
    let parent_changed = state
        .object(object)
        .and_then(|body| body.parent.as_ref())
        .map(|parent| state.survivor(parent))
        != state
            .resolve(&parent.0)
            .map(|parent| state.survivor(parent));
    let after = parent_changed.then(|| {
        crate::log::projection::stage_claims(
            state,
            events.iter().cloned().map(super::super::import::plain),
        )
    });
    let after = after.as_ref().unwrap_or(state);
    let mut subtree = vec![object.clone()];
    subtree.extend(state.members_below(object));
    for scope in &scopes {
        if let Some(refused) = numbering::compare(
            state,
            after,
            scope,
            &subtree,
            &Default::default(),
            crate::memory::numbered::MOVED,
        ) {
            return Err(refused);
        }
    }
    Ok(())
}

/// **The events a rename writes**: the object's row as it stands after, and for
/// a new handle the old one retired and the new one bound.
fn events(
    state: &State,
    object: &ObjectId,
    request: &RenameRequest,
    renamed: &Entity,
) -> Vec<ClaimEvent> {
    let mut body = state
        .object(object)
        .cloned()
        .expect("the object was resolved above");
    body.kind = super::super::KindId(request.to.kind_token().to_string());
    body.parent = renamed
        .parent
        .as_ref()
        .and_then(|parent| state.resolve(&parent.0).cloned());
    let mut events = vec![ClaimEvent::ObjectRevised {
        object: object.clone(),
        body,
    }];
    if request.from != request.to {
        events.push(ClaimEvent::AddressRetired {
            object: object.clone(),
            address: request.from.to_string(),
            day: request.day,
        });
        events.push(ClaimEvent::AddressBound {
            object: object.clone(),
            address: request.to.to_string(),
        });
    }
    events
}

#[cfg(test)]
mod tests;
