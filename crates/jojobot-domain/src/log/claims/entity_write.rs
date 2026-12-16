//! **The entity writes, decided from the State alone.** [`prepare_archive`],
//! [`prepare_restore`], [`prepare_set_prose`] and [`prepare_update_entity`] read a
//! request and the [`State`] and answer with the events the write makes or the one
//! refusal it meets. Pure: no store, no clock (the caller hands the moment in),
//! nothing emitted, and the State is not changed.
//!
//! **The order of refusal is part of the rule.** A request with two faults is
//! told the first:
//!
//! 1. the spelling as a place to write (a kind this process knows), then the
//!    request's own words (the reason of an archive, the prose of a page);
//! 2. the thing: a name nothing holds, then a build-supplied record, then a thing
//!    folded into another;
//! 3. an object bound to an app, written by anyone but that app;
//! 4. the state the write needs: not archived yet (archive), archived (restore);
//! 5. for an edit of labels: the write guard over the new labels, then the
//!    validation of the patch.
//!
//! **A former handle names nothing here**, so a caller is not told a thing was
//! written under a name it no longer wears; a number a member holds names the
//! member (archive and edit; a page is written at an exact handle).

use jiff::Timestamp;

use super::{ClaimEvent, ObjectBody, ObjectId, State};
use crate::actor::Actor;
use crate::memory::guard::EntityMatch;
use crate::memory::{self, Archived, EntityId, MemoryError};

/// **The metadata keys an archive sets on the object**, which the rows keep as
/// the reason and the moment of the archive.
const ARCHIVED_REASON: &str = "archived_reason";
const ARCHIVED_AT: &str = "archived_at";
/// The metadata key that holds the prose of the page.
pub(super) const PROSE: &str = "prose";

/// **One archive, as the caller asks it.** `handle` is the spelling the caller
/// typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRequest {
    pub handle: String,
    pub reason: String,
    pub actor: Actor,
}

/// **The one answer a refused entity write gets.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityRefusal {
    /// The spelling or the reason is no place or no words to write.
    Invalid(MemoryError),
    /// The record is built, not stored: it has no row to change.
    Supplied(String),
    /// A name nothing holds, and the names it resembles.
    Unknown(String, Vec<EntityMatch>),
    /// The thing was folded into another, which is the one to write.
    AlreadyMerged {
        attempted: String,
        into: String,
    },
    AlreadyArchived(String),
    NotArchived(String),
    /// The thing is bound to an app, and the writer is not that app.
    AppOwned {
        attempted: String,
        app: String,
    },
    /// A new label resembles one a thing already wears, and the write goes on
    /// with the token and a reason that tells them apart.
    Blocked {
        attempted: String,
        candidates: Vec<EntityMatch>,
    },
}

impl EntityRefusal {
    /// This refusal as the error the caller reads.
    pub fn error(self) -> MemoryError {
        match self {
            EntityRefusal::Invalid(error) => error,
            EntityRefusal::Supplied(attempted) => MemoryError::SuppliedHandle { attempted },
            EntityRefusal::Unknown(attempted, nearest) => {
                MemoryError::UnknownEntity { attempted, nearest }
            }
            EntityRefusal::AlreadyMerged { attempted, into } => {
                MemoryError::AlreadyMerged { attempted, into }
            }
            EntityRefusal::AlreadyArchived(attempted) => MemoryError::AlreadyArchived { attempted },
            EntityRefusal::NotArchived(attempted) => MemoryError::NotArchived { attempted },
            EntityRefusal::AppOwned { attempted, app } => MemoryError::InvalidEntity(format!(
                "{attempted} is bound to the app {app}, and only that app changes it"
            )),
            // A block is an answer, not an error: the caller reads it first.
            EntityRefusal::Blocked { attempted, .. } => {
                MemoryError::InvalidEntity(format!("'{attempted}' was blocked by the write guard"))
            }
        }
    }
}

impl From<EntityRefusal> for MemoryError {
    fn from(refusal: EntityRefusal) -> Self {
        refusal.error()
    }
}

impl From<EntityRefusal> for super::Declined {
    fn from(refusal: EntityRefusal) -> Self {
        match refusal {
            EntityRefusal::Blocked {
                attempted,
                candidates,
            } => super::Declined::Blocked {
                attempted: EntityId(attempted),
                candidates,
            },
            refused => super::Declined::Refused(refused.error()),
        }
    }
}

/// **What a miss on a spelling offers**, by the State's own answer: the numbers a
/// collection holds for a number nobody holds, and the near names of the listing
/// for any other.
fn nearest(state: &State, spelling: &str) -> Vec<EntityMatch> {
    match state.unknown_entity(&EntityId(spelling.to_string())) {
        MemoryError::UnknownEntity { nearest, .. } => nearest,
        _ => Vec::new(),
    }
}

/// The object a write names, the handle it answers to and its body.
struct Found<'a> {
    object: ObjectId,
    handle: EntityId,
    body: &'a ObjectBody,
}

/// **The object a spelling names, as these writes read it**: a number a member
/// holds names that member, and every other spelling is kept as sent. A former
/// handle names nothing here, so a caller is not told a thing was written under
/// a name it no longer wears.
fn named<'a>(state: &'a State, spelling: &str, by_number: bool) -> Option<&'a ObjectId> {
    let own = state
        .addresses
        .get(spelling)
        .filter(|object| state.objects.contains_key(*object));
    let numbered = || state.member_numbered(&EntityId(spelling.to_string()));
    own.or_else(|| by_number.then(numbered).flatten())
}

/// **Find the thing a write names.** A stored thing only: a record the build
/// supplies has no row, and a thing folded into another is not written.
fn locate<'a>(
    state: &'a State,
    spelling: &str,
    by_number: bool,
) -> Result<Found<'a>, EntityRefusal> {
    let Some(object) = named(state, spelling, by_number) else {
        return Err(EntityRefusal::Unknown(
            spelling.to_string(),
            nearest(state, spelling),
        ));
    };
    let handle = state
        .own_handle_of(object)
        .unwrap_or_else(|| EntityId(spelling.to_string()));
    if state.is_supplied(object) {
        return Err(EntityRefusal::Supplied(handle.to_string()));
    }
    if let Some(survivor) = state.redirects.get(object) {
        return Err(EntityRefusal::AlreadyMerged {
            attempted: handle.to_string(),
            into: state
                .handle_of(survivor)
                .map_or_else(|| survivor.0.clone(), |handle| handle.0),
        });
    }
    let body = &state.objects[object];
    Ok(Found {
        object: object.clone(),
        handle,
        body,
    })
}

/// **A spelling that names a kind this process knows is judged as a place to
/// write.** A spelling with no known kind is left to the lookup: the store that
/// declares the kind judged it before the decision, and a kind only the store
/// holds is not the process's to refuse.
fn unwritable(state: &State, spelling: &str) -> Result<(), EntityRefusal> {
    let id = EntityId(spelling.to_string());
    let kinds = state.kind_set();
    match kinds.standing(id.kind_token()) {
        Ok(()) => memory::validate_write_subject_in(&kinds, &id).map_err(EntityRefusal::Invalid),
        Err(_) => Ok(()),
    }
}

/// **A thing bound to an app is changed by that app alone.** The binding is the
/// object's own, so it survives every write that keeps the object (an archive, a
/// restore, an edit, a page); who may make the write is the one question here.
fn held_by_another_app(found: &Found<'_>, actor: &Actor) -> Result<(), EntityRefusal> {
    match &found.body.bound_to {
        Some(owner) if *actor != Actor::App(owner.clone()) => Err(EntityRefusal::AppOwned {
            attempted: found.handle.to_string(),
            app: owner.to_string(),
        }),
        _ => Ok(()),
    }
}

/// **Decide an archive.** The object is rewritten archived, with the reason and
/// the moment; nothing else of it changes.
pub fn prepare_archive(
    state: &State,
    request: &ArchiveRequest,
    at: Timestamp,
) -> Result<Vec<ClaimEvent>, EntityRefusal> {
    unwritable(state, &request.handle)?;
    memory::validate_field("reason", &request.reason).map_err(EntityRefusal::Invalid)?;
    let found = locate(state, &request.handle, true)?;
    held_by_another_app(&found, &request.actor)?;
    if let Some(caller) = request.actor.bot()
        && let Some(refused) =
            super::prepare::chart::Chart::new(state, &state.declared_types(), &Default::default())
                .refuses_role_change(&found.handle, caller, "archive or restore it", true)
    {
        return Err(EntityRefusal::Invalid(refused));
    }
    if found.body.archived {
        return Err(EntityRefusal::AlreadyArchived(found.handle.to_string()));
    }
    let mut body = found.body.clone();
    body.archived = true;
    body.metadata
        .insert(ARCHIVED_REASON.into(), request.reason.trim().to_string());
    body.metadata.insert(ARCHIVED_AT.into(), at.to_string());
    Ok(vec![ClaimEvent::ObjectRevised {
        object: found.object,
        body,
    }])
}

/// **Decide a restore.** The object is rewritten not archived, and the archive
/// it cleared is handed back: the row no longer says it, and the claim that
/// records the restore needs it.
pub fn prepare_restore(
    state: &State,
    handle: &str,
    actor: &Actor,
) -> Result<(Vec<ClaimEvent>, Archived), EntityRefusal> {
    unwritable(state, handle)?;
    let found = locate(state, handle, true)?;
    held_by_another_app(&found, actor)?;
    if !found.body.archived {
        return Err(EntityRefusal::NotArchived(found.handle.to_string()));
    }
    let mut body = found.body.clone();
    body.archived = false;
    let reason = body.metadata.remove(ARCHIVED_REASON).unwrap_or_default();
    let at = body
        .metadata
        .remove(ARCHIVED_AT)
        .and_then(|at| at.parse().ok())
        .unwrap_or(Timestamp::UNIX_EPOCH);
    Ok((
        vec![ClaimEvent::ObjectRevised {
            object: found.object,
            body,
        }],
        Archived { reason, at },
    ))
}

/// **An edit of a thing's own labels**, decided as the store decides it: the thing
/// is a stored one wearing the exact handle (or the number a member holds), the new
/// labels face the write guard as a creation does, and the patch is validated and
/// applied. The events are one revision of the object, and the thing as it stands
/// after is handed back.
pub fn prepare_update_entity(
    state: &State,
    handle: &str,
    patch: &memory::EntityPatch,
    actor: &Actor,
) -> Result<(Vec<ClaimEvent>, memory::Entity), EntityRefusal> {
    unwritable(state, handle)?;
    let found = match locate(state, handle, true) {
        Err(EntityRefusal::Supplied(supplied)) => {
            // A record the build supplies is no stored thing, and it offers no near
            // name: the name it was asked by is the one it answers to.
            return Err(EntityRefusal::Unknown(supplied, Vec::new()));
        }
        found => found?,
    };
    held_by_another_app(&found, actor)?;
    let known = screened(state);
    let Some(mut entity) = known.iter().find(|row| row.id == found.handle).cloned() else {
        return Err(EntityRefusal::Unknown(
            handle.to_string(),
            nearest(state, handle),
        ));
    };
    if let memory::guard::Decision::Block(candidates) =
        memory::screen_entity_patch(&entity, patch, &known)
    {
        return Err(EntityRefusal::Blocked {
            attempted: found.handle.to_string(),
            candidates,
        });
    }
    memory::apply_entity_patch(&mut entity, patch).map_err(EntityRefusal::Invalid)?;
    let mut body = found.body.clone();
    body.name = entity.name.clone();
    body.aliases = entity.aliases.clone();
    body.source = entity.source.clone();
    match &entity.crm {
        Some(crm) => {
            body.metadata.insert("crm".into(), crm.clone());
        }
        None => {
            body.metadata.remove("crm");
        }
    }
    Ok((
        vec![ClaimEvent::ObjectRevised {
            object: found.object,
            body,
        }],
        entity,
    ))
}

/// **An edit of a supplied record's name and aliases, decided** (rule 508): the
/// operator's keys to store under the overlay, and the record as it reads after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayEdit {
    /// The overlay's keys the edit sets, to be stored as one claim's settings.
    pub fields: std::collections::BTreeMap<String, String>,
    /// What the edit set, in words, for the claim that carries it.
    pub what: &'static str,
    /// The record as it reads after the edit.
    pub after: memory::Entity,
}

/// **Whether a handle names a record the build supplies** and no stored row wears.
pub fn is_supplied_handle(state: &State, handle: &str) -> bool {
    named(state, handle, false).is_some_and(|object| state.is_supplied(object))
}

/// **Decide an edit of a record the build supplies.** `None` when the handle is no
/// supplied record, and the caller edits it as any stored thing. A name or aliases
/// face the screen a rename of a stored thing faces; a source or crm, or an edit
/// that sets neither name nor aliases, is blocked naming the record. Nothing is
/// written here.
pub fn prepare_overlay_edit(
    state: &State,
    handle: &str,
    patch: &memory::EntityPatch,
) -> Result<Option<OverlayEdit>, EntityRefusal> {
    let Some(object) = named(state, handle, false).filter(|o| state.is_supplied(o)) else {
        return Ok(None);
    };
    let Some((bare, held)) = state.supplied_row(object) else {
        return Ok(None);
    };
    let blocked = |attempted: &str| EntityRefusal::Blocked {
        attempted: attempted.to_string(),
        candidates: vec![EntityMatch {
            handle: bare.id.clone(),
            kind: bare.kind,
            name: bare.name.clone(),
            source: bare.source.clone(),
            reason: memory::guard::MatchReason::ExactHandle,
            told_apart_by: None,
        }],
    };
    if patch.name.is_none() && patch.aliases.is_none()
        || patch.source.is_some()
        || patch.crm.is_some()
    {
        return Err(blocked(handle));
    }
    if let Some(name) = &patch.name {
        memory::validate_field("name", name).map_err(EntityRefusal::Invalid)?;
    }
    if let Some(aliases) = &patch.aliases {
        memory::validate_aliases(aliases).map_err(EntityRefusal::Invalid)?;
    }
    let current = memory::owned::overlaid(&bare, &held);
    if let memory::guard::Decision::Block(candidates) =
        memory::screen_entity_patch(&current, patch, &screened(state))
    {
        return Err(EntityRefusal::Blocked {
            attempted: handle.to_string(),
            candidates,
        });
    }
    let fields = memory::owned::overlay_fields(patch.name.as_deref(), patch.aliases.as_deref());
    let mut merged = held;
    merged.extend(fields.clone());
    let what = match (patch.name.is_some(), patch.aliases.is_some()) {
        (true, true) => "name and aliases",
        (true, false) => "name",
        _ => "aliases",
    };
    Ok(Some(OverlayEdit {
        fields,
        what,
        after: memory::owned::overlaid(&bare, &merged),
    }))
}

/// **Every thing a new label is screened against**: the listing, with the
/// operator's name and aliases laid over each record the build supplies, so the
/// screen sees the names a read shows.
fn screened(state: &State) -> Vec<memory::Entity> {
    let declared = state.declared_types();
    state
        .listing()
        .into_iter()
        .map(|row| match state.resolve(row.id.as_str()) {
            Some(object) if state.is_supplied(object) => {
                memory::owned::overlaid(&row, &state.fields(object, &declared))
            }
            _ => row,
        })
        .collect()
}

/// **The thing an edit that changes nothing names**: the stored thing wearing
/// exactly this handle, or the name nothing holds and the names it resembles.
pub fn entity_named(state: &State, handle: &str) -> Result<memory::Entity, EntityRefusal> {
    state
        .listing()
        .into_iter()
        .find(|row| row.id.as_str() == handle)
        .ok_or_else(|| EntityRefusal::Unknown(handle.to_string(), nearest(state, handle)))
}

/// **A creation**, decided as the store decides it: the new thing's own fields are
/// validated, its labels face the write guard (a near name is a block that a token
/// and a reason lift, an exact handle never is), and its parent must exist and not
/// be itself. `key` is the permanent identity the caller minted for the new object,
/// free in the store the caller reads. The events are the object and the binding of
/// its handle, and the thing as it stands after is handed back.
pub fn prepare_add_entity(
    state: &State,
    new: &memory::NewEntity,
    key: &ObjectId,
) -> Result<(Vec<ClaimEvent>, memory::Entity), EntityRefusal> {
    memory::validate_minted_slug(&new.id).map_err(EntityRefusal::Invalid)?;
    memory::validate_entity(
        &state.kind_set(),
        &new.id,
        &new.name,
        &new.aliases,
        &new.source,
        new.crm.as_deref(),
        new.parent.as_ref(),
    )
    .map_err(EntityRefusal::Invalid)?;
    let known = screened(state);
    // The parent is the thing a number a member holds names, else as it was sent.
    let parent_object = new
        .parent
        .as_ref()
        .and_then(|parent| named(state, parent.as_str(), true));
    let parent = new.parent.as_ref().map(|sent| {
        parent_object
            .and_then(|object| state.own_handle_of(object))
            .unwrap_or_else(|| sent.clone())
    });
    if let memory::guard::Decision::Block(candidates) = memory::guard::decide_creating(
        &new.id,
        &new.labels(),
        parent.as_ref(),
        &known,
        new.override_token.as_deref(),
        new.override_reason.as_deref(),
    ) {
        return Err(EntityRefusal::Blocked {
            attempted: new.id.to_string(),
            candidates,
        });
    }
    let entity = memory::Entity {
        folded_names: Vec::new(),
        kind: new.id.kind().expect("a validated id has a kind"),
        id: new.id.clone(),
        name: new.name.trim().to_string(),
        aliases: new
            .aliases
            .iter()
            .map(|alias| alias.trim().to_string())
            .collect(),
        source: new.source.trim().to_string(),
        crm: new.crm.as_ref().map(|crm| crm.trim().to_string()),
        parent: parent.clone(),
        boot: new.boot,
        merged_into: None,
        badge: Some(key.0.clone()),
        archived: None,
    };
    if let Some(parent) = &parent
        && let memory::guard::Decision::Block(candidates) =
            memory::guard::decide_parent(&entity, parent, &known)
    {
        return Err(EntityRefusal::Blocked {
            attempted: parent.to_string(),
            candidates,
        });
    }
    let mut metadata = std::collections::BTreeMap::new();
    metadata.insert("badge".to_string(), key.0.clone());
    if let Some(crm) = &entity.crm {
        metadata.insert("crm".to_string(), crm.clone());
    }
    let body = ObjectBody {
        kind: super::KindId(entity.kind.as_token().to_string()),
        parent: parent_object.cloned(),
        name: entity.name.clone(),
        source: entity.source.clone(),
        aliases: entity.aliases.clone(),
        boot: Some(entity.boot.as_token().to_string()),
        metadata,
        archived: false,
        bound_to: None,
    };
    Ok((
        vec![
            ClaimEvent::ObjectCreated {
                object: key.clone(),
                body,
            },
            ClaimEvent::AddressBound {
                object: key.clone(),
                address: new.id.to_string(),
            },
        ],
        entity,
    ))
}

/// **One replacement of a thing's prose, as the caller asks it.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProseRequest {
    pub handle: String,
    pub prose: String,
    pub actor: Actor,
}

/// **Decide a replacement of prose.** The object is rewritten holding the prose
/// as the store keeps it, and that text is handed back. The handle is the exact
/// one the thing wears: a number a member holds is not a page to write. A record
/// the build supplies holds the page on its supply identity.
pub fn prepare_set_prose(
    state: &State,
    request: &ProseRequest,
) -> Result<(Vec<ClaimEvent>, String), EntityRefusal> {
    unwritable(state, &request.handle)?;
    memory::validate_prose(&request.prose).map_err(EntityRefusal::Invalid)?;
    let found = match locate(state, &request.handle, false) {
        // A record the build supplies holds the operator's page on its supply
        // identity, below the build's own (rule 508).
        Err(EntityRefusal::Supplied(handle)) => {
            let unknown = || EntityRefusal::Unknown(handle.clone(), Vec::new());
            let object = named(state, &request.handle, false)
                .filter(|object| state.is_supplied(object))
                .ok_or_else(unknown)?;
            let body = state.objects.get(object).ok_or_else(unknown)?;
            Found {
                object: object.clone(),
                handle: EntityId(handle),
                body,
            }
        }
        found => found?,
    };
    held_by_another_app(&found, &request.actor)?;
    memory::owned::guard_extension(state.supplied_prose(&found.object), &request.prose)
        .map_err(EntityRefusal::Invalid)?;
    let stored = memory::normalize_prose(&request.prose);
    let mut body = found.body.clone();
    body.metadata.insert(PROSE.into(), stored.clone());
    Ok((
        vec![ClaimEvent::ObjectRevised {
            object: found.object,
            body,
        }],
        stored,
    ))
}

#[cfg(test)]
mod tests;
