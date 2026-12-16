//! A log world for the pure domain: a write handle and a reads handle over one State, with
//! only the append boundary in memory.

use crate::log::projection::FamilyLender;
use crate::memory::{EntityId, kinds};

/// The write handle decides normally; only the append boundary is in memory.
/// Reads and stored-binding controls inspect the same applied log State.
pub(crate) struct StateLog(pub(crate) std::sync::Mutex<crate::log::claims::State>);

impl FamilyLender for StateLog {
    fn lend(&self, read: &mut dyn FnMut(crate::log::projection::FamilyView<'_>)) -> bool {
        self.0.lend(read)
    }
}

#[async_trait::async_trait]
impl crate::log::projection::FamilyPort for StateLog {
    async fn settle(&self) -> Result<(), crate::log::LogError> {
        Ok(())
    }
    async fn submit(
        &self,
        receipt: Option<(crate::request::Reservation, String)>,
        members: Vec<crate::log::projection::Member>,
        _at: jiff::Timestamp,
    ) -> Result<(), crate::log::LogError> {
        assert!(receipt.is_none(), "these cases append claims alone");
        let mut state = self.0.lock().expect("the State lock");
        for member in members {
            let crate::log::projection::Member::Claims(event) = member else {
                panic!("these cases append claims alone");
            };
            state.apply(&event);
        }
        Ok(())
    }
}

impl StateLog {
    pub(crate) fn stored_fields(
        &self,
        handle: &EntityId,
    ) -> std::collections::BTreeMap<String, String> {
        let state = self.0.lock().expect("the State lock");
        state.fields(
            state.resolve(handle.as_str()).expect("the holder"),
            &state.declared_types(),
        )
    }
    pub(crate) fn stored_scan(&self, handle: &EntityId) -> crate::memory::search::DocScan {
        let state = self.0.lock().expect("the State lock");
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
    std::sync::Arc<StateLog>,
) {
    let mut state = crate::log::claims::State::default();
    for event in crate::log::claims::import::reconcile_kinds(&state, &kinds::SHIPPED, &[]) {
        state.apply(&event);
    }
    let port = std::sync::Arc::new(StateLog(std::sync::Mutex::new(state)));
    (
        crate::log::claims::Writes::over_log(port.clone(), crate::clock::Clock::Real),
        crate::log::claims::Reads::new(port.clone(), std::sync::Arc::new(|| Ok(()))),
        port,
    )
}
