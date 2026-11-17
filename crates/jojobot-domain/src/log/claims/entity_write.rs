//! **The entity writes, decided from the State alone.** [`prepare_archive`] and
//! [`prepare_restore`] read a request and the [`State`] and answer with the
//! events the write makes or the one refusal it meets. Pure: no store, no clock
//! (the caller hands the moment in), nothing emitted, and the State is not
//! changed.
//!
//! **The order of refusal is part of the rule.** A request with two faults is
//! told the first:
//!
//! 1. the spelling as a place to write (a kind this process knows), then the
//!    reason (archive only);
//! 2. the thing: a build-supplied record, then a name nothing holds, then a thing
//!    folded into another;
//! 3. the state the write needs: not archived yet (archive), archived (restore).
//!
//! A replacement of prose is judged as an archive is, with its own words in place
//! of the reason.

use jiff::Timestamp;

use super::import::SUPPLY_PREFIX;
use super::prepare::candidates;
use super::{ClaimEvent, ObjectBody, ObjectId, State};
use crate::memory::guard::EntityMatch;
use crate::memory::{self, Archived, EntityId, MemoryError};

/// **The metadata keys an archive sets on the object**, which the rows keep as
/// the reason and the moment of the archive.
const ARCHIVED_REASON: &str = "archived_reason";
const ARCHIVED_AT: &str = "archived_at";
/// The metadata key that holds the prose of the page.
const PROSE: &str = "prose";

/// **One archive, as the caller asks it.** `handle` is the spelling the caller
/// typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRequest {
    pub handle: String,
    pub reason: String,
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
            // A block is an answer, not an error: the caller reads it first.
            EntityRefusal::Blocked { attempted, .. } => {
                MemoryError::InvalidEntity(format!("'{attempted}' was blocked by the write guard"))
            }
        }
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
    let numbered = || {
        let (collection, number) =
            memory::numbered::numbered_handle(&EntityId(spelling.to_string()))?;
        // The collection may itself be a number a member holds: a nested address.
        // The collection may have been renamed: a handle it wore names it still.
        let container = state
            .resolve(collection.as_str())
            .or_else(|| named(state, collection.as_str(), true))
            .or_else(|| {
                state
                    .canonical_handle(collection.as_str())
                    .and_then(|current| state.resolve(current.as_str()))
            })?;
        let key = state.numbers_by(container)?;
        state.numbered_member(container, &key, number)
    };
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
            candidates::of(state, spelling),
        ));
    };
    let handle = state
        .own_handle_of(object)
        .unwrap_or_else(|| EntityId(spelling.to_string()));
    if object.0.starts_with(SUPPLY_PREFIX) {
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
fn unwritable(spelling: &str) -> Result<(), EntityRefusal> {
    let id = EntityId(spelling.to_string());
    match id.kind() {
        Some(_) => memory::validate_write_subject(&id).map_err(EntityRefusal::Invalid),
        None => Ok(()),
    }
}

/// **Decide an archive.** The object is rewritten archived, with the reason and
/// the moment; nothing else of it changes.
pub fn prepare_archive(
    state: &State,
    request: &ArchiveRequest,
    at: Timestamp,
) -> Result<Vec<ClaimEvent>, EntityRefusal> {
    unwritable(&request.handle)?;
    memory::validate_field("reason", &request.reason).map_err(EntityRefusal::Invalid)?;
    let found = locate(state, &request.handle, true)?;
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
) -> Result<(Vec<ClaimEvent>, Archived), EntityRefusal> {
    unwritable(handle)?;
    let found = locate(state, handle, true)?;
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
) -> Result<(Vec<ClaimEvent>, memory::Entity), EntityRefusal> {
    unwritable(handle)?;
    let found = match locate(state, handle, true) {
        Err(EntityRefusal::Supplied(supplied)) => {
            return Err(EntityRefusal::Unknown(
                supplied,
                candidates::of(state, handle),
            ));
        }
        found => found?,
    };
    let known = screened(state);
    let Some(mut entity) = known.iter().find(|row| row.id == found.handle).cloned() else {
        return Err(EntityRefusal::Unknown(
            handle.to_string(),
            candidates::of(state, handle),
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

/// **Every thing a new label is screened against**: the listing, with the
/// operator's name and aliases laid over each record the build supplies, so the
/// screen sees the names a read shows.
fn screened(state: &State) -> Vec<memory::Entity> {
    let declared = state.declared_types();
    state
        .listing()
        .into_iter()
        .map(|row| match state.resolve(row.id.as_str()) {
            Some(object) if object.0.starts_with(SUPPLY_PREFIX) => {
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
        .ok_or_else(|| EntityRefusal::Unknown(handle.to_string(), candidates::of(state, handle)))
}

/// **One replacement of a thing's prose, as the caller asks it.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProseRequest {
    pub handle: String,
    pub prose: String,
}

/// **Decide a replacement of prose.** The object is rewritten holding the prose
/// as the store keeps it, and that text is handed back. The handle is the exact
/// one the thing wears: a number a member holds is not a page to write. A record
/// the build supplies has no row to hold a page, so it is a name nothing stored
/// holds.
pub fn prepare_set_prose(
    state: &State,
    request: &ProseRequest,
) -> Result<(Vec<ClaimEvent>, String), EntityRefusal> {
    unwritable(&request.handle)?;
    memory::validate_prose(&request.prose).map_err(EntityRefusal::Invalid)?;
    let found = match locate(state, &request.handle, false) {
        Err(EntityRefusal::Supplied(handle)) => {
            return Err(EntityRefusal::Unknown(
                handle,
                candidates::of(state, &request.handle),
            ));
        }
        found => found?,
    };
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
