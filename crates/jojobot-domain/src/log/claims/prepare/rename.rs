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

use super::super::import::SUPPLY_PREFIX;
use super::super::{ClaimEvent, ObjectId, State};
use super::{Declined, candidates, numbering};
use crate::memory::guard::{self, Decision};
use crate::memory::numbered::{Change, Reach};
use crate::memory::types::DeclaredType;
use crate::memory::{self, Entity, EntityId, MemoryError, capacity};

/// Inputs the claims State cannot read, captured for this rename call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameInputs {
    pub caller: Option<EntityId>,
    pub mailboxes: Option<Result<Vec<crate::mailbox::Mailbox>, crate::mailbox::MailboxError>>,
    pub boot: Option<super::BootFloor>,
}

tokio::task_local! { static RENAME_INPUTS: RenameInputs; }

impl RenameInputs {
    pub fn current() -> Self {
        RENAME_INPUTS.try_with(Clone::clone).unwrap_or_default()
    }

    pub async fn within<F: std::future::Future>(self, work: F) -> F::Output {
        RENAME_INPUTS.scope(self, work).await
    }
}

/// **One rename, as the caller asks it.** Every name is a spelling the caller
/// typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRequest {
    pub inputs: RenameInputs,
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
        if from.kind() == Some(EntityKind::ROLE)
            && let Some(caller) = &self.inputs.caller
            && let Some(role) = state.entity(from)
        {
            let heads = super::chart::Chart::new(state, declared, &Default::default()).heads();
            if role.parent.as_ref() != Some(caller) && !heads.contains(caller) {
                let mut allowed: Vec<_> = role.parent.into_iter().collect();
                allowed.extend(heads);
                return Err(MemoryError::HandleDeclined {
                    role: from.clone(),
                    reparent: self.parent.is_some(),
                    allowed,
                });
            }
        }
        if let Some(refused) = crate::voucher::refuses_engine_only_write(to) {
            return Err(refused);
        }
        let person = Some(EntityKind::PERSON);
        if to.kind() != person
            && let Some(instance) = state.resolve(crate::memory::INSTANCE_RECORD)
        {
            let held = state.fields_served(instance, declared);
            let held = crate::memory::with_manager_served(&held, |stored| {
                state
                    .handle(&ObjectId(stored.to_string()))
                    .unwrap_or_else(|| stored.clone())
            });
            if let Some(operator) = held.get(crate::memory::OPERATOR) {
                let now = state
                    .canonical_handle(from.as_str())
                    .unwrap_or_else(|| from.clone());
                if now.as_str() == operator.trim() {
                    return Err(MemoryError::RenameWouldUnseatTheOperator {
                        from: from.clone(),
                        to: to.clone(),
                    });
                }
            }
        }
        let boxes = match &self.inputs.mailboxes {
            Some(Ok(boxes)) => boxes.as_slice(),
            Some(Err(error)) => return Err(MemoryError::MailboxRead(Box::new(error.clone()))),
            None => &[],
        };
        if boxes.iter().any(|mailbox| &mailbox.owner == from) {
            if (from.kind() == person) != (to.kind() == person) {
                return Err(MemoryError::MailboxRenameWouldChangeWhoMayRead {
                    from: from.clone(),
                    to: to.clone(),
                });
            }
            let name = crate::mailbox::MailboxName::named_for(to);
            if let Some(existing) = boxes
                .iter()
                .find(|mailbox| mailbox.name == name && &mailbox.owner != from)
            {
                return Err(MemoryError::MailboxRenameWouldCollide {
                    from: from.clone(),
                    to: to.clone(),
                    name: name.0,
                    owner: existing.owner.clone(),
                });
            }
        }
        if from.kind() == Some(EntityKind::BOT)
            && to.kind() == Some(EntityKind::BOT)
            && let Some(floor) = &self.inputs.boot
        {
            let budget = crate::text::BOOT_ANSWER.budget;
            if floor.after > budget && floor.after > floor.before {
                return Err(MemoryError::BootTooHeavy {
                    subject: to.to_string(),
                    floor: floor.after,
                    budget,
                    parts: floor.parts.clone(),
                    stamp_margin: 0,
                    purpose_cap: None,
                });
            }
        }
        Ok(())
    }
}

/// **Decide one rename over the state.**
pub fn prepare_rename(
    state: &State,
    declared: &[DeclaredType],
    request: &RenameRequest,
) -> Result<Vec<ClaimEvent>, Declined> {
    let numbered = request.numbered_source(state).map(|from| RenameRequest {
        from,
        ..request.clone()
    });
    let request = numbered.as_ref().unwrap_or(request);
    let (from, to) = (&request.from, &request.to);
    request
        .check_context(state, declared)
        .map_err(Declined::Refused)?;
    memory::validate_write_subject(from).map_err(Declined::Refused)?;
    let Some(object) = state.address_object(&from.0).cloned() else {
        // A spelling a thing gave up is told where the thing went; any other is
        // a name nothing holds.
        return Err(Declined::Refused(match state.canonical_handle(&from.0) {
            Some(now) => MemoryError::HandleMoved {
                attempted: from.to_string(),
                now: now.to_string(),
            },
            None => MemoryError::UnknownEntity {
                attempted: from.to_string(),
                nearest: candidates::of(state, &from.0),
            },
        }));
    };
    // A record the build supplies is real and has no row of its own to move.
    if object.0.starts_with(SUPPLY_PREFIX) {
        return Err(Declined::Refused(MemoryError::SuppliedHandle {
            attempted: from.to_string(),
        }));
    }
    if state.survivor(&object) != &object {
        let into = state
            .canonical_handle(&from.0)
            .unwrap_or_else(|| from.clone());
        return Err(Declined::Refused(MemoryError::AlreadyMerged {
            attempted: from.to_string(),
            into: into.to_string(),
        }));
    }
    let Some(entity) = state.entity(from) else {
        return Err(Declined::Refused(MemoryError::HandleMoved {
            attempted: from.to_string(),
            now: state
                .canonical_handle(&from.0)
                .map_or_else(String::new, |now| now.to_string()),
        }));
    };
    // An object bound to an app stays in its kind: the app declared it as one.
    if let Some(owner) = state
        .object(&object)
        .and_then(|held| held.bound_to.as_ref())
        && from.kind() != to.kind()
    {
        return Err(Declined::Refused(MemoryError::InvalidEntity(format!(
            "{from} is bound to the app {owner}, and stays the kind it is"
        ))));
    }
    let parent = request.parent.as_ref().map(|spelled| {
        state
            .member_numbered(spelled)
            .and_then(|object| state.handle(object))
            .or_else(|| state.canonical_handle(&spelled.0))
            .unwrap_or_else(|| spelled.clone())
    });
    if from == to && unchanged(state, &entity, parent.as_ref()) {
        return Err(Declined::Refused(MemoryError::NothingToRename {
            attempted: from.to_string(),
        }));
    }
    let effective_parent = parent.clone().or_else(|| entity.parent.clone());
    memory::validate_entity(
        to,
        &entity.name,
        &entity.aliases,
        &entity.source,
        entity.crm.as_deref(),
        effective_parent.as_ref(),
    )
    .map_err(Declined::Refused)?;
    let renamed = Entity {
        id: to.clone(),
        kind: to.kind().expect("validated above"),
        parent: effective_parent,
        ..entity.clone()
    };
    screens(state, request, &renamed, parent.as_ref())?;
    // The row projection cannot leave a former-handle row without its badge.
    if entity.badge.is_none() {
        return Err(Declined::Refused(MemoryError::Store(format!(
            "{} carries no badge, so its document has no id — the startup fill did not \
             reach it",
            entity.id
        ))));
    }
    if renamed.kind != entity.kind {
        retype_fits(state, declared, &object, to, &renamed)?;
    }
    if let Some(parent) = &parent {
        reparent_numbers(state, declared, &object, parent)?;
    }
    Ok(events(state, &object, request, &renamed))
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
) -> Result<(), Declined> {
    let known = state.listing();
    let earlier_selves = memory::folded_into(&request.from, &known).unwrap_or_default();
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
        return Err(Declined::Blocked {
            attempted: request.to.clone(),
            candidates,
        });
    }
    if let Some(parent) = parent
        && let Decision::Block(candidates) = guard::decide_parent(renamed, parent, &others)
    {
        return Err(Declined::Blocked {
            attempted: parent.clone(),
            candidates,
        });
    }
    Ok(())
}

/// **A retype faces the ceiling of the kind it becomes.**
fn retype_fits(
    state: &State,
    declared: &[DeclaredType],
    object: &ObjectId,
    to: &EntityId,
    renamed: &Entity,
) -> Result<(), Declined> {
    let held = state.fields(object, declared);
    let filed: Vec<memory::Fact> = state
        .active_records(object)
        .into_iter()
        .filter_map(|record| state.fact(record))
        .collect();
    let live = capacity::live_records(&filed);
    match capacity::admit(
        capacity::Container {
            handle: to,
            kind: Some(renamed.kind),
            held: &held,
        },
        &live,
        0,
        false,
    ) {
        capacity::Admission::Refused(refused) => Err(Declined::Refused(refused)),
        _ => Ok(()),
    }
}

/// **A move faces the numbering of the collections it leaves and joins**: the
/// thing and everything under it, against the collections above them and those
/// at or above the new parent.
fn reparent_numbers(
    state: &State,
    declared: &[DeclaredType],
    object: &ObjectId,
    parent: &EntityId,
) -> Result<(), Declined> {
    let mut subtree = vec![object.clone()];
    subtree.extend(state.members_below(object));
    let handle = |at: &ObjectId| {
        state
            .handle_of(at)
            .unwrap_or_else(|| EntityId(at.0.clone()))
    };
    let change = Change {
        moved: subtree
            .iter()
            .map(|at| (handle(at), state.fields(at, declared)))
            .collect(),
        ..Default::default()
    };
    let mut reach = Reach::default();
    // A collection is judged once, and the chain marks it even when a touched
    // thing already brought its scope in.
    let add = |container: &ObjectId, key: &str, chain: bool, reach: &mut Reach| {
        let scope = numbering::collection_for_move(state, declared, container, key);
        if chain {
            reach.chain.insert(scope.collection.clone());
        }
        if !reach
            .scopes
            .iter()
            .any(|s| s.collection == scope.collection)
        {
            reach.scopes.push(scope);
        }
    };
    for at in &subtree {
        for (container, key) in state.numbering_scopes(at) {
            add(&container, &key, false, &mut reach);
        }
    }
    if let Some(new_parent) = state.resolve(&parent.0).cloned() {
        let own = state
            .numbers_by(&new_parent)
            .map(|key| (new_parent.clone(), key));
        for (container, key) in own.into_iter().chain(state.numbering_scopes(&new_parent)) {
            add(&container, &key, true, &mut reach);
        }
    }
    match reach.refuses(&change) {
        Some(refusal) => Err(Declined::Refused(refusal)),
        None => Ok(()),
    }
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
