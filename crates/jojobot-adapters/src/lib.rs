//! Anti-corruption layer — the concrete clients for each fronted life-layer
//! service. Each adapter implements a port defined in `jojobot-domain::life`
//! and quarantines that service's quirks, so the domain never grows a
//! dependency on a wire format.
//!
//! **Memory, mailboxes and sessions all front on [`dolt`]**, a SQL store
//! jojobot spawns and supervises itself: an entity is a row, a fact is a row
//! under it, a message is a row in a box. The search projection ([`search`])
//! sits over the same port. CalDAV and Raindrop clients are still pending.
//!
//! **One store, so [`owners`] no longer spans two.** It is still the port a
//! mailbox asks whether a handle resolves, because the question crosses a
//! context rather than a store: mail does not know what an entity is.

pub(crate) mod claims_capture;
pub mod claims_import;
pub mod claims_log;
pub(crate) mod claims_patch;
pub use claims_patch::report_must;
pub mod deferred_counts;
pub mod dolt;
pub mod dolt_log;
pub mod fold;
pub mod follower;
pub mod ledger_log;
pub(crate) mod ledger_seam;
pub mod log_snapshot;
pub mod nudge;
pub mod observe;
pub mod owners;
pub mod search;
pub mod served_state;
pub mod snapshot_keeper;
pub mod teaching_log;
pub mod writer;
pub mod writer_log;

// The port helper the suites share lives behind this feature, exactly as the
// domain's fake and its contract do: test support that ships is test support
// in the product.
#[cfg(any(test, feature = "testing"))]
pub mod counted;

#[cfg(any(test, feature = "testing"))]
pub mod counted_rails;

#[cfg(any(test, feature = "testing"))]
pub mod fold_agreement;

#[cfg(any(test, feature = "testing"))]
pub mod fold_battery;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(any(test, feature = "testing"))]
pub mod fold_rails_battery;

#[cfg(any(test, feature = "testing"))]
mod log_capture;

#[cfg(test)]
mod fold_image_tests;

#[cfg(test)]
mod fold_rails_image_tests;

#[cfg(test)]
mod fold_dropped_tests;

#[cfg(test)]
mod writer_recovery_tests;

#[cfg(test)]
mod writer_recovery_outcome_tests;

#[cfg(test)]
mod ledger_seam_tests;
