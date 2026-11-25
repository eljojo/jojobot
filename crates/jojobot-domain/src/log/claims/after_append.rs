//! **What a write that landed tells the layers that follow the log.** A verb that goes
//! through the log path never passes the store's own wrappers, so the things those
//! wrappers did after a write (publish what changed so the search index reads it again,
//! bump the generation a read of the write summary serves, count the call for the
//! observer) are one hook, called once by every verb after its batch has landed. It is
//! defined here and implemented where the layers are (rule 498).
//!
//! **It runs after the append and never before**, like the heartbeat home
//! ([`super::lease_home`]): a batch that did not land (indeterminate or refused) calls
//! nothing, so no layer follows a write the log does not hold. A hook cannot fail the
//! call: the write has landed.

use std::time::Duration;

use async_trait::async_trait;

use super::{ClaimEvent, State};
use crate::log::Event;
use crate::memory::EntityId;

/// **What one landed write did**, as a layer that follows the log needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    /// The verb, named as the port names it (`add_entity`, `capture`, `merge`).
    pub verb: &'static str,
    /// The things the batch touched, each under the handle it wears now; a handle a
    /// rename or a merge retired is named too, so a reader of the old name is told.
    pub touched: Vec<EntityId>,
    /// Whether a handle moved: a rename, or a merge folding one thing into another.
    pub names_changed: bool,
    /// How long the verb took from its settle to its append.
    pub elapsed: Duration,
}

/// **The layers that follow the log**: told once for each write that landed.
#[async_trait]
pub trait AfterAppend: Send + Sync {
    /// The write has landed. It never fails the call.
    async fn landed(&self, landed: &Landed);
}

/// **The things a batch touched and whether a handle moved**, read over the State the
/// batch has been applied to.
pub fn touched_by(state: &State, events: &[Event<ClaimEvent>]) -> (Vec<EntityId>, bool) {
    let mut touched: Vec<EntityId> = Vec::new();
    let mut names_changed = false;
    let mut add = |id: EntityId| {
        if !touched.contains(&id) {
            touched.push(id);
        }
    };
    for event in events {
        match &event.payload {
            ClaimEvent::ObjectCreated { object, .. }
            | ClaimEvent::ObjectRevised { object, .. }
            | ClaimEvent::ObjectBaselined { object, .. }
            | ClaimEvent::AddressBound { object, .. } => {
                if let Some(handle) = state.handle(object) {
                    add(handle);
                }
            }
            ClaimEvent::AddressRetired { address, .. } => {
                names_changed = true;
                add(EntityId(address.clone()));
            }
            ClaimEvent::ObjectsMerged {
                folded, survivor, ..
            }
            | ClaimEvent::ObjectRedirected { folded, survivor } => {
                names_changed = true;
                for object in [folded, survivor] {
                    if let Some(handle) = state.handle(object) {
                        add(handle);
                    }
                }
            }
            ClaimEvent::RecordCreated { claim, .. } | ClaimEvent::RecordRevised { claim, .. } => {
                if let Some(handle) = state.handle(&claim.home) {
                    add(handle);
                }
            }
            ClaimEvent::FieldWritten { subject, .. } | ClaimEvent::FieldRemoved { subject, .. } => {
                if let Some(handle) = state.handle(subject) {
                    add(handle);
                }
            }
            _ => {}
        }
    }
    (touched, names_changed)
}
