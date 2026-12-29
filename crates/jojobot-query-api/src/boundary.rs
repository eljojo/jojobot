//! A consumer reads a moment through the handle and finds things in it.
//!
//! ```
//! use jojobot_query_api::{EntityId, QueryHandle};
//! fn is_there(handle: &QueryHandle, name: &EntityId) -> bool {
//!     handle.moment().found(name).is_some()
//! }
//! ```
//!
//! The same consumer cannot name what writes through this boundary, nor what the moments
//! are read from.
//!
//! ```compile_fail,E0432
//! use jojobot_query_api::Writes;
//! ```
//!
//! ```compile_fail,E0432
//! use jojobot_query_api::Reads;
//! ```
