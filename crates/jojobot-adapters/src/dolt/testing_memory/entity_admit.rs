//! **Archive and restore, decided over the claims State the writer holds.** The
//! domain decides ([`jojobot_domain::log::claims::entity_write`]); what it admits
//! joins the transaction's batch, and the entity row is written from the object
//! the event carries, so the row is a projection of the event and nothing here
//! chooses a value.
//!
//! **A write that reaches this store with no writer job is refused**, because
//! the decision has no State to read.

use super::*;

impl DoltMemory {}
