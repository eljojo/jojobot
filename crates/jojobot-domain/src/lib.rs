//! jojobot's domain — pure, deterministic, no I/O and no MCP.
//!
//! The bounded contexts below are the assistant's method expressed as a
//! ubiquitous language. Each module is one context: its types, its invariants
//! and the ports its adapters implement, so the compiler and the tests hold
//! the method that used to live in prose.

pub mod actor;
pub mod app;
pub mod attention;
pub mod challenge;
pub mod clock;
pub mod handle;
pub mod life;
pub mod log;
pub mod mailbox;
pub mod memory;
pub mod override_token;
pub mod push;
pub mod recurrence;
pub mod request;
pub mod session;
pub mod teaching;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text;
pub mod trust;
pub mod usage;
pub mod voucher;
