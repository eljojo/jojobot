//! What the claims State answers through the served read and write handles.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use jojobot_domain::memory::{
    EntityId, Fact, FactAddress, search,
    types::{self, DeclaredType},
};

mod kind_tests;
mod landed_tests;
mod reads_differential_tests;
mod state_lists_tests;
mod supplied_over_the_fold_tests;
mod tests;
