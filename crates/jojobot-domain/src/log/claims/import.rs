//! **Today's claim, field and identity rows as events.** Pure: it maps decoded
//! row values, reads no store and runs no SQL. Identity resolution precedes it:
//! every [`ObjectId`] here is the permanent key a row is filed under, never a
//! handle (rule 268), and a pointer a row holds is already resolved.
//!
//! **Nothing is invented.** A moment is the row's own and stays the source's
//! (`imported_source_time`); a row with no moment has none, and a write with no
//! pointer to its claim write has no writer and no run. Rows an older build
//! repaired arrive repaired: the row repairs run before this mapping (rule 706).
//!
//! **A retained row is evidence of its state, not of a sequence of acts**, as in
//! `request::events`. The history a row keeps (the writes of a claim, the
//! writes of a key) maps one event for one row; a merge is not replayed, its
//! result is: the writes of a folded thing arrive on the survivor at the place
//! the merge ledger put them (`merge::apply_merges`, the one rule), and
//! [`ClaimEvent::ObjectsMerged`] then carries only the redirect.
//!
//! Not mapped, because [`ClaimEvent`] has no kind for them: `type_write`,
//! `fact_event_metadata` and a claim's `event_kind`.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{ClaimEvent, KindId, ObjectBody};
use crate::actor::Actor;
use crate::log::{Event, ObjectId, RecordId, RunId};
use crate::memory::types::Origin;

#[cfg(any(test, feature = "testing"))]
pub use super::supply::testing::{reconcile_kinds, reconcile_shipped_declarations};

/// The envelope kind and meaning every imported claim event wears.
pub const EVENT_KIND: &str = "claim";
pub const MEANING_VERSION: u32 = 1;

/// **The identity a supplied record has in the log.** Deterministic from its
/// handle, so the same handle gives the same key on every boot and every retry.
/// It carries a `/`, which no badge and no handle can hold, so no stored key can
/// take it. A handle is an address and may be renamed by a later build; this key
/// does not move with it.
pub fn supply_identity(handle: &str) -> ObjectId {
    ObjectId(format!("{SUPPLY_PREFIX}{handle}"))
}

/// **What every supply identity begins with.** The rows file a supplied record by
/// its handle, so a reader of a row that holds a State object turns this prefix
/// back into the handle.
pub const SUPPLY_PREFIX: &str = "supplied/";

/// **The event that ends an import**, after the `mapped` events the mapping made.
pub fn import_completed(mapped: usize) -> Event<ClaimEvent> {
    plain(ClaimEvent::ImportCompleted {
        events: mapped as u64,
    })
}

/// **What every kind object's identity begins with.** It carries a `/`, which no
/// badge and no handle can hold, and it is neither the supply prefix nor the adopted
/// one, so no record the build supplies can ever share a kind object's identity,
/// whatever handle it is first supplied under.
pub const KIND_PREFIX: &str = "kinds/";

/// **The identity of a kind's object in the log**, minted here and nowhere else.
/// It is never bound to an address.
pub fn kind_identity(token: &str) -> ObjectId {
    ObjectId(format!("{KIND_PREFIX}{token}"))
}

pub(crate) fn kind_body(token: &str, origin: Origin, archived: bool) -> ObjectBody {
    ObjectBody {
        kind: KindId(super::KIND_OBJECT.to_string()),
        parent: None,
        name: token.to_string(),
        source: String::new(),
        aliases: Vec::new(),
        boot: None,
        metadata: BTreeMap::from([(
            super::KIND_ORIGIN_KEY.to_string(),
            origin.as_token().to_string(),
        )]),
        archived,
        bound_to: None,
    }
}

/// **The identity a claim is filed under in the log**: the home and the local id
/// it was created under. A merge moves no row, so it keeps this identity and
/// only changes the label the claim is served under.
pub fn record_id(home: &ObjectId, local: &str) -> RecordId {
    RecordId(format!("{}/{}", home.0, local))
}

fn envelope(
    actor: Option<Actor>,
    run: Option<String>,
    at: Option<Timestamp>,
    payload: ClaimEvent,
) -> Event<ClaimEvent> {
    Event {
        run: run.map(RunId),
        imported_source_time: at,
        ..Event::new(EVENT_KIND, MEANING_VERSION, actor, payload)
    }
}

pub(crate) fn plain(payload: ClaimEvent) -> Event<ClaimEvent> {
    envelope(None, None, None, payload)
}

/// **A claims event a writer emits when it writes, not when an import reads.**
/// The envelope carries the moment the store took the write in and the run that
/// made it; an import's events carry neither.
pub fn live(payload: ClaimEvent, at: Timestamp, run: Option<String>) -> Event<ClaimEvent> {
    Event {
        written_at: Some(at),
        ..envelope(None, run, None, payload)
    }
}

/// The importer and the row types it reads. Only a test or the `testing` feature
/// builds it.
#[cfg(any(test, feature = "testing"))]
mod importer;
#[cfg(any(test, feature = "testing"))]
pub use importer::*;

#[cfg(any(test, feature = "testing"))]
mod write_origin;

#[cfg(test)]
mod tests;
