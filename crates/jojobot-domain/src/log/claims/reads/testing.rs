//! What only the cases call.

use super::*;
use crate::log::claims::Retirement;

impl State {
    /// **The handles things no longer wear**, each with the badge of the thing that
    /// wore it and the day it stopped being current: by handle, and for one handle
    /// the latest retirement first.
    pub fn former_handles(&self) -> Vec<memory::FormerHandle> {
        let mut formers: Vec<&Retirement> = self.retirements.iter().rev().collect();
        // Stable, so for one handle the latest retirement stays first.
        formers.sort_by(|a, b| a.address.cmp(&b.address));
        formers
            .into_iter()
            .map(|retired| memory::FormerHandle {
                former: EntityId(retired.address.clone()),
                badge: retired.object.0.clone(),
                changed_at: retired.day,
            })
            .collect()
    }
}
