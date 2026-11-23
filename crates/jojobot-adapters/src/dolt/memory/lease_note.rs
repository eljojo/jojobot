//! **A role's claim of its seat rides the heartbeat home.** A claim writes the key
//! `claimed_at` on a role, and the heartbeat row of that role must not keep the
//! moment of a previous claimant. The claim is decided over the claims State and
//! its events are what a write has to show for it, so the note is made from the
//! events a decision admitted and from nothing a row says.

use std::sync::Arc;

use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, FieldValue};

use super::*;
use crate::ledger_seam::Seam;

impl DoltMemory {
    /// **Note, in `tx`, each claim of a seat the admitted events make.** A key write
    /// of `claimed_at` on a thing that holds a role's state clears the heartbeat home
    /// of that role. Every other event is passed over.
    pub(super) async fn note_role_claims(
        &self,
        tx: &mut Transaction<'_, MySql>,
        seam: &Arc<Seam>,
        events: &[Event<ClaimEvent>],
    ) -> Result<(), MemoryError> {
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
            if key.0 != jojobot_domain::session::ROLE_CLAIMED_AT {
                continue;
            }
            let Some(handle) = seam.read_claims(|state| state.handle(subject)) else {
                continue;
            };
            let thing = seam.read_claims(|state| super::row_writer::storage_key_in(state, subject));
            if self.role_state_of(tx, &handle, &thing).await?.is_some() {
                Self::note_lease_write(tx, &thing, None, moment, &self.clock).await?;
            }
        }
        Ok(())
    }
}
