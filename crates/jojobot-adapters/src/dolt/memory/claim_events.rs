//! **The events of a merge added to its transaction's one batch.**
//!
//! A claim write is decided over the claims State and its events join the batch
//! as the decision admitted them. A merge adds the events its decision staged and
//! its own event here, in the transaction that makes it.

use super::*;

impl DoltMemory {}

#[cfg(test)]
mod tests;
