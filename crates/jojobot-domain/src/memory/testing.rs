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
    FactId, FactPatch, FactStatus, FieldWrite, Guarded, MAX_KEY_CHARS, MemoryError, Merge,
    NewEntity, NewFact, Standing, apply_entity_patch,
    guard::{self, Decision},
    merge_account, normalize_content, normalize_details, normalize_prose, retraction_of,
    screen_entity_patch, search, validate_edge_in, validate_entity, validate_field, validate_prose,
    validate_write_subject_in,
};

/// **The reads handle over the State a store lends**, for a case that reads through
/// the handle what the store wrote. A store that lends no State is a mistake of the
/// case: nothing beneath the handle answers.
pub fn reads_of(store: &LogMemory) -> crate::log::claims::Reads {
    store.reads().clone()
}

/// **One rename event: a handle a thing used to answer to, and the badge it
/// still answers to under whatever handle it wears now** (rule 243).
///
/// Kept forever, one row per event: the reference this exists to protect is
/// one written under the FIRST handle a thing ever wore, so keeping only the
/// newest former handle would break exactly that case — silently, since a
/// miss on it would read no differently from a handle that never existed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormerHandle {
    /// The handle this thing no longer answers to.
    pub former: EntityId,
    /// The badge it answers to now — never the handle, which is what makes
    /// this survive the thing being renamed again after this event.
    pub badge: String,
    /// The day this handle stopped being current.
    pub changed_at: jiff::civil::Date,
}

/// **What a retraction leaves behind: two rows, and both come back.**
///
/// The marked record and the account of why it was marked are one answer,
/// because they are one story — handing back only the mark would leave the
/// caller holding a record it could not explain, and handing back only the
/// account would not prove the mark landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retraction {
    /// The row that was taken back: same id, same content, same place, now
    /// marked as retracted.
    pub retracted: Fact,
    /// The retraction itself — a dated event naming what it takes back.
    pub record: Fact,
}

/// **Every write on a thing, at once**: what the cases compare two memories by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyTrails {
    /// The history of every key any write on the thing ever named.
    pub history: std::collections::BTreeMap<String, Vec<FieldWrite>>,
    /// The keys each claim keeps off the thing, by its label. One that keeps none off has no entry.
    pub kept_off: std::collections::BTreeMap<FactId, std::collections::BTreeSet<String>>,
    /// Every write of a key that stays on its claim, oldest first within a key.
    pub record_writes: Vec<RecordFieldWrite>,
}

/// One write of a key that stays on the claim that carried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFieldWrite {
    pub fact: FactId,
    pub key: String,
    /// Its place among the writes of this key on this thing, from one.
    pub ordinal: u64,
    /// What the write put there; `None` says it took the key off.
    pub value: Option<String>,
    pub written_at: Option<jiff::Timestamp>,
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
