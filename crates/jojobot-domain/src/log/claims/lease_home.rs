//! **HEARTBEAT (rule 743): the home a role's renewals are kept in.** A renewal is a
//! heartbeat: the holder is alive and only the moment changes, so no event records it.
//! The moment is kept in a row of the heartbeat home, replaced in place, and in the
//! State's overlay, which serves a role's lease as the newer of the log's write of
//! `claimed_at` and the overlay's renewal. This is permanent by the operator's ruling,
//! so nothing here carries a release date.
//!
//! **The home follows the batch and is never atomic with it.** A write that lands on
//! the log and moves a lease has already written `claimed_at` as an event, which drops
//! the overlay; the home only holds a copy of a moment the log has. So the step below
//! runs after the append and never before:
//!
//! - a batch that did not land (indeterminate or refused) writes nothing to the home;
//!   the next write settles from the log;
//! - a home write that fails after the append does not fail the call, because the write
//!   landed and the log holds the moment; the hook says it failed where it can log;
//! - a home written before a batch that then fails would serve a renewal that never
//!   landed, and a home cleared for a claim that then fails could lapse a live lease.
//!
//! **One definition serves every write that can move a lease** (rule 498): a capture, a
//! group, an edit and an act call [`after_append`], and a renewal that appends nothing
//! calls [`renew_in_place`].

use async_trait::async_trait;
use jiff::Timestamp;

use super::capture_write::Lent;
use super::{ClaimEvent, FieldValue};
use crate::log::Event;
use crate::memory::{
    EntityId, Fact, FactAddress, FactPatch, FactStatus, MemoryError, is_a_plain_renewal,
    refuses_role_write, role_named_by,
};
use crate::session::{ROLE_CLAIMED_AT, RoleMoveKind, role_state};

/// **The heartbeat home**, as a write asks of it. The store implements it; a case
/// implements it over a map, with faults.
#[async_trait]
pub trait LeaseHome: Send + Sync {
    /// The renewal currently kept for this role, with the moment the row was kept.
    async fn renewal(&self, role: &EntityId) -> Result<Option<(String, Timestamp)>, MemoryError>;

    /// Keep `moment` as the renewal of the role filed under `role`, replacing the row.
    /// Answers the instant the row was kept, which the State's overlay is noted with.
    async fn keep(&self, role: &EntityId, moment: &str) -> Result<Timestamp, MemoryError>;

    /// Keep a renewal that appends nothing to the log, and leave the signal the search
    /// index reads, so it sees the new moment as a change. `handle` is the thing the
    /// role is, `session` the run that renewed it.
    async fn keep_in_place(
        &self,
        role: &EntityId,
        handle: &EntityId,
        moment: &str,
        session: Option<&str>,
    ) -> Result<Timestamp, MemoryError>;

    /// Clear the row of the role, so it never holds a previous claimant's moment.
    async fn clear(&self, role: &EntityId) -> Result<(), MemoryError>;
}

/// A claim must see a renewal the State has not learned yet. Judge the newer
/// heartbeat against the key's write age without changing the served State.
pub async fn check_claim(
    home: &dyn LeaseHome,
    view: &Lent<'_>,
    subject: &EntityId,
    fields: &std::collections::BTreeMap<String, String>,
) -> Result<(), MemoryError> {
    let Some(role) = role_named_by(subject) else {
        return Ok(());
    };
    if crate::session::role_claim_in(fields).is_none() {
        return Ok(());
    }
    let held = view.view(|state| {
        let object = state.resolve(subject.as_str())?;
        let declared = state.declared_types_shared();
        Some((
            storage_key_in(state, object),
            state.fields(object, &declared),
            state.held_since(object, &declared),
        ))
    })?;
    let Some((key, held, ages)) = held else {
        return Ok(());
    };
    let renewal = home.renewal(&key).await?;
    let held = crate::session::with_the_renewal_laid_over(
        held,
        &ages,
        renewal
            .as_ref()
            .map(|(moment, kept)| (moment.as_str(), *kept)),
    );
    match refuses_role_write(&role, None, fields, &role_state(Some(&held))) {
        Some(refused) => Err(refused),
        None => Ok(()),
    }
}

/// **The moment a renewal of a role's lease carries**, for an edit that is one.
pub fn renewal_moment(patch: &FactPatch) -> Option<String> {
    patch
        .role_move
        .as_ref()
        .filter(|moved| moved.kind == RoleMoveKind::Renew)
        .and(patch.fields.get(ROLE_CLAIMED_AT))
        .cloned()
}

/// **What each write of a role's `claimed_at` in `events` does to the home**, after
/// the batch landed: the one that is `renewal` keeps its moment, and every other
/// clears the row. A write of the key on a thing that is no role is passed over. The
/// State's overlay is noted from the moment kept. A home that cannot be written is the
/// hook's to report: the call has landed and is not failed.
pub async fn after_append(
    home: &dyn LeaseHome,
    view: &Lent<'_>,
    events: &[Event<ClaimEvent>],
    renewal: Option<&str>,
) {
    for event in events {
        let ClaimEvent::FieldWritten {
            subject,
            key,
            write: FieldValue::Set(moment),
            ..
        } = &event.payload
        else {
            continue;
        };
        if key.0 != ROLE_CLAIMED_AT {
            continue;
        }
        let Ok(Some((handle, thing))) = view.view(|state| {
            state
                .handle(subject)
                .map(|h| (h, storage_key_in(state, subject)))
        }) else {
            continue;
        };
        if role_named_by(&handle).is_none() {
            continue;
        }
        if renewal == Some(moment.as_str()) {
            if let Ok(kept_at) = home.keep(&thing, moment).await {
                let _ = view.view(|state| {
                    state.note_lease(handle.as_str(), moment, kept_at, Some(kept_at))
                });
            }
        } else {
            let _ = home.clear(&thing).await;
        }
    }
}

/// **A plain renewal of a role's lease, which overwrites the moment and appends
/// nothing**, decided over the State: the claim and the lease are read from it, which
/// holds the claim wherever a merge moved it and carries the last renewal as its
/// overlay. `None` for every other edit, and for a renewal that has something to
/// refuse or no live moment to overwrite: the edit is then decided on the log.
///
/// **Not an id's write**: a renewal overwrites a moment and is its own repeat, so it
/// spends no request id. A failed answer is read back from the home: the renewal
/// landed when its requested moment is there. Otherwise the call keeps its error,
/// because the home write is the whole write.
pub async fn renew_in_place(
    home: &dyn LeaseHome,
    view: &Lent<'_>,
    address: &FactAddress,
    patch: &FactPatch,
) -> Result<Option<Fact>, MemoryError> {
    let Some(moment) = patch.fields.get(ROLE_CLAIMED_AT) else {
        return Ok(None);
    };
    if !is_a_plain_renewal(patch) || patch.expected_revision.is_some() {
        return Ok(None);
    }
    let held = view.view(|state| {
        let located = state.claim_at(&address.to_string())?;
        let fact = state.fact(&located.record)?;
        let key = storage_key_in(state, &located.home);
        let role = role_named_by(&fact.home)?;
        let object = state.resolve(fact.home.as_str())?;
        let fields = state.fields(object, &state.declared_types());
        Some((fact, key, role, role_state(Some(&fields))))
    })?;
    let Some((fact, key, role, lease)) = held else {
        return Ok(None);
    };
    // A claim that also carries an edge, a source, a ref or a mark is served the
    // ordinary way, as is a renewal the role refuses.
    if fact.status == FactStatus::Archived
        || fact.edge.is_some()
        || fact.derived_from.is_some()
        || !fact.refs.is_empty()
        || !fact.stands_for.is_empty()
        || refuses_role_write(&role, patch.role_move.as_ref(), &patch.fields, &lease).is_some()
        // The role holds no live moment yet: its first renewal is an append.
        || lease.claimed_at.is_none()
    {
        return Ok(None);
    }
    let handle = fact.home.clone();
    let kept_at = match home
        .keep_in_place(&key, &handle, moment, patch.session.as_deref())
        .await
    {
        Ok(kept_at) => kept_at,
        Err(error) => match home.renewal(&key).await {
            Ok(Some((kept_moment, kept_at))) if kept_moment == *moment => kept_at,
            _ => return Err(error),
        },
    };
    view.view(|state| state.note_lease(handle.as_str(), moment, kept_at, Some(kept_at)))?;
    let mut fields = fact.fields.clone();
    fields.insert(ROLE_CLAIMED_AT.to_string(), moment.clone());
    Ok(Some(Fact {
        fields,
        home: handle.clone(),
        subject: handle,
        ..fact
    }))
}

/// **The key the rows file a State object under.** A stored thing is filed under its
/// own id. A record the build supplies has no row, so the rows file it by the handle
/// it answers to; the State names it by its permanent supply identity, which no row
/// reader looks for.
pub fn storage_key_in(state: &super::State, object: &crate::log::ObjectId) -> EntityId {
    match object.0.strip_prefix(super::import::SUPPLY_PREFIX) {
        Some(first_handle) => state
            .handle(object)
            .unwrap_or_else(|| EntityId(first_handle.to_string())),
        None => EntityId(object.0.clone()),
    }
}
