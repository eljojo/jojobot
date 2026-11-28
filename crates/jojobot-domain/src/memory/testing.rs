//! Test support for the [`Memory`](super::Memory) port — **never shipped**.
//!
//! Gated behind `feature = "testing"` (and `cfg(test)` in this crate), so it is
//! present for tests here and in downstream crates but absent from every
//! production binary. It holds two things:
//!
//! * [`InMemoryMemory`] — the fake adapter. The fast TDD loop runs against it:
//!   no network, milliseconds.
//! * the **contract** — one behavioural spec (`contract::*`) that every adapter
//!   of the port must satisfy. It runs against the fake (proving the fake
//!   faithful) and against the real Dolt adapter (proving it conforms), so
//!   the two can't drift.

// The contract files take these through `use super::*`; a build that leaves the contract out
// of its target leaves them unused.
#[allow(unused_imports)]
use super::{
    Archived, ClaimWrite, Edge, Entity, EntityId, EntityKind, EntityPatch, Fact, FactAddress,
    FactId, FactPatch, FactStatus, FieldWrite, FormerHandle, Guarded, MAX_KEY_CHARS, MERGED_FROM,
    Memory, MemoryError, Merge, NewEntity, NewFact, Retraction, Standing, apply_entity_patch,
    apply_fact_patch,
    guard::{self, Decision},
    merge_account, normalize_content, normalize_details, normalize_prose, resolve_handle,
    retraction_of, screen_entity_patch, search, standing_of, validate_edge_in, validate_entity,
    validate_field, validate_new_fact_in, validate_prose, validate_write_subject_in,
};

/// **The reads handle over the State a store lends**, for a case that reads through
/// the handle what the store wrote. A store that lends no State is a mistake of the
/// case: nothing beneath the handle answers.
pub fn reads_of<M: Memory + ?Sized>(store: &M) -> crate::log::claims::Reads {
    crate::log::claims::Reads::new(
        store
            .claims_lender()
            .expect("the store under test lends a claims State"),
        std::sync::Arc::new(|| Ok(())),
    )
}

mod clock_handle;
mod merge_pause;
mod port;
pub use clock_handle::ClockHandle;
pub use merge_pause::MergePause;
pub use port::{LogMemory, LogWorld};
#[cfg(test)]
mod mention_state_reader_tests;
#[cfg(test)]
pub(crate) mod state_log;

/// The behavioural contract every [`Memory`] adapter must satisfy. Each function
/// is a self-contained spec run against a live store. Assertions are
/// **subset-based** — they check that what was captured comes back, never exact
/// totals — so a shared/pre-populated store (real Dolt) passes without a
/// reset, and cross-doc local-id reuse never trips them.
///
/// Handles here are deliberately far apart (≥3 edits): the write guard is on the
/// write path now, so contract entities that looked alike would flag each other.
/// Every fixture is a **synthetic placeholder** — this is user-agnostic software
/// and carries no user PII, not even in test data.
pub mod contract;
