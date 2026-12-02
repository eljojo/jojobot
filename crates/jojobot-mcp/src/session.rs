//! **Sessions** — one mortal run of a bot, keeping its own record.
//!
//! Four verbs, four files. [`wire`] renders a session and its chronology;
//! [`declined`] is the context's refusals. The machinery a session write runs
//! through — resolving the caller, materializing the card under the gate — is
//! not here: it belongs to whoever is calling, and lives in `caller`.

use rmcp::{
    ErrorData as McpError, handler::server::router::tool::ToolRouter,
    handler::server::wrapper::Parameters, model::*, schemars, tool, tool_router,
};

use crate::*;

pub mod amend_journal;
pub mod challenge;
pub mod declined;
#[cfg(test)]
pub(crate) mod faults;
pub mod journal;
pub mod list_runs;
#[cfg(test)]
pub(crate) mod probes;
pub(crate) mod renewals;
pub mod role_write;
#[cfg(test)]
pub(crate) mod scripted;
#[cfg(test)]
mod takeover_tests;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod unreadable_every_field_tests;
pub mod voucher_write;
pub mod window;
#[cfg(test)]
mod window_tests;
pub mod wire;
pub mod wrap_session;

pub use amend_journal::AmendJournalArgs;
pub use journal::JournalArgs;
pub use list_runs::ListRunsArgs;
pub use wrap_session::WrapSessionArgs;

pub(crate) use declined::*;
pub(crate) use wire::*;

/// This context's half of the surface — one router per verb file, summed.
pub(crate) fn router() -> ToolRouter<Jojobot> {
    Jojobot::amend_journal_router()
        + Jojobot::journal_router()
        + Jojobot::list_runs_router()
        + Jojobot::wrap_session_router()
}
