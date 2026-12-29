//! A log world for the pure domain: a write handle and a reads handle over one State, with
//! only the append boundary in memory.

use crate::log::testing::Unlogged;
use crate::memory::{EntityId, kinds};

impl Unlogged {
    pub(crate) fn stored_fields(
        &self,
        handle: &EntityId,
    ) -> std::collections::BTreeMap<String, String> {
        let now = crate::log::projection::Keeper::now(self);
        let state = &now.claims;
        state.fields(
            state.resolve(handle.as_str()).expect("the holder"),
            &state.declared_types(),
        )
    }
    pub(crate) fn stored_scan(&self, handle: &EntityId) -> crate::memory::search::DocScan {
        let now = crate::log::projection::Keeper::now(self);
        let state = &now.claims;
        state
            .document_scan(
                state.resolve(handle.as_str()).expect("the holder"),
                &state.declared_types(),
            )
            .expect("the holder has a scan")
    }
}

pub(crate) fn state_log() -> (
    crate::log::claims::Writes,
    crate::log::claims::Reads,
    std::sync::Arc<Unlogged>,
) {
    let mut state = crate::log::claims::State::default();
    for event in crate::log::claims::import::reconcile_kinds(&state, &kinds::SHIPPED, &[]) {
        state.apply(&event);
    }
    let port = std::sync::Arc::new(Unlogged::of(state));
    (
        crate::log::claims::Writes::over_log(port.clone(), crate::clock::Clock::Real),
        crate::log::claims::Reads::new(port.clone()),
        port,
    )
}
