//! **What a run was told already.** Some rules of jojobot reach a session only when it needs
//! them: that a second claim does not erase the first, before it decides not to write one. An
//! answer tells such a lesson once a run, and the log keeps that it did.
//!
//! A lesson is a string its teller chooses, so a new one is no change here. A run is known by its
//! name from its boot on, before it writes anything: the sessions a lesson is for often only read.

pub mod events;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
