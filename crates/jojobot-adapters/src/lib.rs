//! Anti-corruption layer — the concrete clients for each fronted life-layer
//! service. Each adapter implements a persistence port defined in `jojobot-domain`
//! and quarantines that service's quirks, so the domain never grows a
//! dependency on a wire format.
//!
//! Claims and mail append to the shared log and read its State. Sessions retain
//! their [`dolt`] port until their family switch. The search projection
//! ([`search`]) reads those same handles. CalDAV and Raindrop clients are still pending.

pub mod claims_import;
pub mod claims_log;
pub(crate) mod claims_patch;
pub mod counting;
pub mod dolt;
pub mod dolt_log;
pub mod family_codec;
pub mod fold;
pub mod follower;
mod import_activation;
pub mod ledger_log;
pub(crate) mod ledger_seam;
pub mod log_snapshot;
pub mod mail_import;
pub mod nudge;
pub mod observe;
pub mod replica;
pub mod search;
pub mod served_state;
pub mod session_import;
pub mod snapshot_keeper;
pub mod teaching_log;
pub mod writer;
pub mod writer_log;

// The port helper the suites share lives behind this feature, exactly as the
// domain's fake and its contract do: test support that ships is test support
// in the product.
#[cfg(any(test, feature = "testing"))]
pub mod counted_rails;

#[cfg(any(test, feature = "testing"))]
pub mod fold_agreement;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(any(test, feature = "testing"))]
mod log_capture;

#[cfg(test)]
mod fold_image_tests;

#[cfg(test)]
mod fold_dropped_tests;

#[cfg(test)]
mod writer_recovery_tests;

#[cfg(test)]
mod writer_recovery_outcome_tests;

#[cfg(test)]
mod served_run_bots_tests;

#[cfg(test)]
mod session_marks_tests;

#[cfg(test)]
mod ledger_seam_tests;

#[cfg(test)]
mod push_tests;

#[cfg(test)]
mod capture_admission_tests;

#[cfg(test)]
mod claim_events_tests;

#[cfg(test)]
mod entity_events_tests;

#[cfg(test)]
mod memory_writer_tests;

#[cfg(test)]
mod rename_rows_tests;

#[cfg(test)]
mod row_writer_tests;

#[cfg(test)]
mod serial_tests;

#[cfg(test)]
mod serial_verbs_tests;
