//! **Which things a landed batch touched**, for the layers that follow the log
//! ([`crate::log::watch`]).

use super::{ClaimEvent, State};
use crate::log::Event;
use crate::log::watch::Landed;
use crate::memory::EntityId;

impl ClaimEvent {
    /// Whether the event moves a handle, so every text that names the thing reads otherwise.
    pub fn moves_a_handle(&self) -> bool {
        matches!(
            self,
            ClaimEvent::AddressRetired { .. }
                | ClaimEvent::ObjectsMerged { .. }
                | ClaimEvent::ObjectRedirected { .. }
        )
    }
}

/// **The things a batch touched and whether a handle moved**, read over the State the
/// batch has been applied to.
pub fn touched_by(state: &State, events: &[Event<ClaimEvent>]) -> Landed {
    let mut touched: Vec<EntityId> = Vec::new();
    let mut names_changed = false;
    let mut add = |id: EntityId| {
        if !touched.contains(&id) {
            touched.push(id);
        }
    };
    // Staged claims can name the survivor before the merge event, and an object
    // revision can name the new handle before its retirement. Publish the move first.
    for event in events
        .iter()
        .filter(|event| event.payload.moves_a_handle())
        .chain(
            events
                .iter()
                .filter(|event| !event.payload.moves_a_handle()),
        )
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
    Landed {
        touched,
        names_changed,
    }
}
