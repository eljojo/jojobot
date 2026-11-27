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
    /// The retired handle comes before its replacement or survivor.
    pub touched: Vec<EntityId>,
    /// Whether a handle moved: a rename, or a merge folding one thing into another.
    pub names_changed: bool,
    /// How long the verb took from its settle to its append.
    pub elapsed: Duration,
}

/// **How a call of the log path ended**, named as the observed store names it: an answer
/// (a block is an answer) is `Ok`, a store failure is `StoreError`, and any other error is
/// a refusal. A write whose outcome is not known is a refusal, as it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOutcome {
    Ok,
    Refused,
    StoreError,
}

/// **One call of a verb of the log path, whatever came of it.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub verb: &'static str,
    pub outcome: CallOutcome,
    /// From the moment the verb was entered to the moment it answered, so the time it
    /// waited in the writer's queue is part of it.
    pub elapsed: Duration,
}

/// **The layers that follow the log.**
#[async_trait]
pub trait AfterAppend: Send + Sync {
    /// The write has landed: told once, after the append. It never fails the call.
    async fn landed(&self, _landed: &Landed) {}

    /// The call has ended, as it landed or as it did not: told for every call of a verb that
    /// held a log, so a layer that counts calls loses none to the log path.
    async fn finished(&self, _finished: &Finished) {}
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
    // Staged claims can name the survivor before the merge event, and an object
    // revision can name the new handle before its retirement. Publish the move first.
    let moves_handle = |event: &Event<ClaimEvent>| {
        matches!(
            &event.payload,
            ClaimEvent::AddressRetired { .. }
                | ClaimEvent::ObjectsMerged { .. }
                | ClaimEvent::ObjectRedirected { .. }
        )
    };
    for event in events
        .iter()
        .filter(|event| moves_handle(event))
        .chain(events.iter().filter(|event| !moves_handle(event)))
    {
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
                // **The folded object by the handle it wears itself**: `State::handle` follows
                // the merge and would name the survivor twice, so the index would keep the
                // document it holds under the folded name.
                if let Some(handle) = state.own_handle(folded) {
                    add(handle);
                }
                if let Some(handle) = state.handle(survivor) {
                    add(handle);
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
            // **A declaration folds again the things that hold the keys it names**, and what
            // they hold may be what the declaration changed (a key that becomes a counter holds
            // the sum of its writes), so each holder is read again. A withdrawal happens at the
            // boot's reconcile, before anything reads, and is not published.
            ClaimEvent::TypeDeclared { kind, declaration } => {
                for handle in state.holders_of_declared_keys(kind, declaration) {
                    add(handle);
                }
            }
            _ => {}
        }
    }
    (touched, names_changed)
}
