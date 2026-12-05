//! Memory — facts, portraits, rules-and-receipts.
//!
//! Provenance is a *type*, not a convention: a fact the user stated is
//! testimony; anything derived is inference, and inference is the default.
//! Making this an enum means every place that consumes a fact must decide how
//! it treats the two — the compiler lists the sites.
//!
//! This module carries the [`Memory`] port and the records it moves — the
//! [`Entity`] (a noun, one of ten [`EntityKind`]s) and the [`Fact`] (an
//! assertion about one). Six verbs, bound by one invariant: a write succeeds
//! only if the read path returns it. There is no privileged owner entity — the
//! user is a person like any other. The port is pure (no rmcp, no reqwest);
//! adapters behind it (the in-memory fake, the real store) live outside this
//! crate, and the write guard ([`guard`]) sits on their write paths.
//!
//! **This is user-agnostic software: no user PII, fixtures included.** Records
//! name roles and synthetic placeholders; every real specific is data, read from
//! the store at runtime.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

mod validation;
pub use validation::*;
mod typed_guard;
pub use typed_guard::{guard_fit, validate_edge, validate_edge_in, validate_resolved_edge};

pub mod authorship;
pub(crate) mod bookkeeping;
pub mod bot_request;
pub mod capacity;
pub mod claim_walk;
pub mod document;
pub mod done_gate;
pub mod entitlement;
pub mod entries;
mod field_writes;
pub mod filter;
pub use field_writes::{FieldWrite, KeyTrails, RecordFieldWrite};
pub mod completion;
pub mod dependencies;
pub mod graph;
pub mod guard;
pub use guard::Override;
pub mod holders;
pub mod kinds;
pub mod likeness;
mod links;
pub mod list;
pub mod mention;
pub mod merge;
pub mod must;
pub mod numbered;
pub mod order;
pub mod owned;
mod prose_rules;
pub mod readiness;
pub mod receipt;
pub mod rename_reason;
pub mod restore_history;
pub mod review;
pub mod search;
pub mod seats;
mod stale_claim;
pub use stale_claim::{refuses_a_displaced_backing, refuses_a_stale_revision};
#[cfg(any(test, feature = "testing"))]
pub mod stored;
pub mod text_edit;
pub mod thread_writers;
pub mod types;
pub mod unmapped;
pub mod view_inputs;
pub mod words;
pub mod write_origin;

pub use links::*;

pub use receipt::Receipt;
pub use seats::{CarriedSeats, carried_seats_status};

pub use prose_rules::{RESERVED_PROSE_LINES, normalize_prose, validate_prose};

mod identity;
pub use identity::*;
mod claim;
pub use claim::*;
mod licensing;
pub use licensing::*;
mod room;
pub use room::*;
mod write_classes;
pub use write_classes::*;
mod fold;
pub use fold::*;
mod events;
pub use events::*;
mod refusal;
pub use refusal::*;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
mod owner_table_tests;
#[cfg(test)]
mod stored_describing_keys;
#[cfg(test)]
mod tests;
