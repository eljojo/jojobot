//! Test support for the memory port over the log, [`LogMemory`] — **never shipped**.
//!
//! Gated behind `feature = "testing"` (and `cfg(test)` in this crate), so it is
//! present for tests here and in downstream crates but absent from every
//! production binary. It holds:
//!
//! * [`LogMemory`] — the port over a log world: every write goes through the write
//!   handle and every read through the reads handle, the path the served process runs.
//! * the **contract** — one behavioural spec (`contract::*`) run over that port, so
//!   what the contract holds is what the log path does.

// The contract files take these through `use super::*`; a build that leaves the contract out
// of its target leaves them unused.
#[allow(unused_imports)]
use super::{
    Archived, ClaimWrite, Edge, Entity, EntityId, EntityKind, EntityPatch, Fact, FactAddress,
    FactId, FactPatch, FactStatus, FieldWrite, FormerHandle, Guarded, MAX_KEY_CHARS, MemoryError,
    Merge, NewEntity, NewFact, Retraction, Standing, apply_entity_patch, apply_fact_patch,
    guard::{self, Decision},
    merge_account, normalize_content, normalize_details, normalize_prose, resolve_handle,
    retraction_of, screen_entity_patch, search, standing_of, validate_edge_in, validate_entity,
    validate_field, validate_new_fact_in, validate_prose, validate_write_subject_in,
};

/// **The reads handle over the State a store lends**, for a case that reads through
/// the handle what the store wrote. A store that lends no State is a mistake of the
/// case: nothing beneath the handle answers.
pub fn reads_of(store: &LogMemory) -> crate::log::claims::Reads {
    crate::log::claims::Reads::new(
        store
            .claims_lender()
            .expect("the store under test lends a claims State"),
        std::sync::Arc::new(|| Ok(())),
    )
}

mod clock_handle;
mod holding;
mod merge_pause;
mod port;
pub mod walked;
pub use super::claim::testing::settle_rewrite;
pub use super::identity::testing::resolve_handle;
pub use clock_handle::ClockHandle;
pub use holding::holding_by_reading;
pub use merge_pause::MergePause;
pub use port::{LogMemory, LogWorld};
#[cfg(test)]
mod mention_state_reader_tests;
#[cfg(test)]
pub(crate) mod state_log;

/// The behavioural contract [`LogMemory`] must satisfy, over the write handle and
/// the reads of one log. Each function is a self-contained spec run against a live
/// store. Assertions are **subset-based** — they check that what was captured
/// comes back, never exact totals — so a shared/pre-populated store (real Dolt)
/// passes without a reset, and cross-doc local-id reuse never trips them.
///
/// Handles here are deliberately far apart (≥3 edits): the write guard is on the
/// write path now, so contract entities that looked alike would flag each other.
/// Every fixture is a **synthetic placeholder** — this is user-agnostic software
/// and carries no user PII, not even in test data.
pub mod contract;
