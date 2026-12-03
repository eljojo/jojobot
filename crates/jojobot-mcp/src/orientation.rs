//! **Orientation** — coming online: what jojobot is, what exists right now,
//! and, when a bot is named, who you are and which run you are on.
//!
//! `start_here` is the one door and there is deliberately no second. The verb
//! file is thin; the work is next to it — [`orient`] assembles the world and
//! the snapshot, [`identity`] the charter, rules and owned box, [`attach`] the
//! session. [`essay`] is the prose itself.

use rmcp::{
    ErrorData as McpError, handler::server::router::tool::ToolRouter,
    handler::server::wrapper::Parameters, model::*, schemars, tool, tool_router,
};

use crate::*;

mod agent_binding;
pub mod attach;
mod boot_block;
mod carried_role;
pub mod charter;
pub mod compaction;
#[cfg(test)]
mod compaction_tests;
pub mod essay;
#[cfg(test)]
mod finished_agent_tests;
pub mod floor;
#[cfg(test)]
mod floor_guard_tests;
#[cfg(test)]
mod floor_merge_tests;
#[cfg(test)]
mod floor_unmeasured_tests;
pub mod identity;
pub mod in_flight;
pub mod instance_zone;
pub mod orient;
pub mod ping;
#[cfg(test)]
mod rules_index_tests;
pub mod skill_beside_bot;
pub mod skills;
pub mod start_here;
mod takeover_note;

pub use start_here::OrientArgs;

pub(crate) use identity::{Answering, booting_unknown};

/// This context's half of the surface — one router per verb file, summed.
pub(crate) fn router() -> ToolRouter<Jojobot> {
    Jojobot::ping_router() + Jojobot::start_here_router()
}
