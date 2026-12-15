//! A log world for the pure domain: a write handle and a reads handle over one State, with
//! only the append boundary in memory.

use crate::memory::{EntityId, kinds};

/// The write handle decides normally; only the append boundary is in memory.
/// Reads and stored-binding controls inspect the same applied log State.
pub(crate) struct StateLog(pub(crate) std::sync::Mutex<crate::log::claims::State>);

impl crate::log::claims::ClaimsLender for StateLog {
    fn lend(&self, read: &mut dyn FnMut(&crate::log::claims::State)) -> bool {
        read(&self.0.lock().expect("the State lock"));
        true
    }
}

// This claims-only test log has no mail or session events.
impl crate::log::projection::FamilyLender for StateLog {
    fn lend(&self, read: &mut dyn FnMut(crate::log::projection::FamilyView<'_>)) -> bool {
        let state = self.0.lock().expect("the State lock");
        read(crate::log::projection::FamilyView {
            claims: &state.clone().into(),
            mail: &Default::default(),
            sessions: &Default::default(),
            position: crate::log::Position(0),
        });
        true
    }
}

#[async_trait::async_trait]
impl crate::log::claims::WritePort for StateLog {
    async fn settle(&self) -> Result<(), crate::memory::MemoryError> {
        Ok(())
    }
    async fn submit(
        &self,
        receipt: Option<(crate::request::Reservation, String)>,
        ledger: Vec<crate::request::events::LedgerEvent>,
        claims: Vec<crate::log::Event<crate::log::claims::ClaimEvent>>,
        _at: jiff::Timestamp,
    ) -> Result<(), crate::memory::MemoryError> {
        assert!(
            receipt.is_none() && ledger.is_empty(),
            "these cases append claims alone"
        );
        let mut state = self.0.lock().expect("the State lock");
        for event in claims {
            state.apply(&event);
        }
        Ok(())
    }
    fn app_attempt(
        &self,
        _key: &crate::request::events::AppKey,
    ) -> Result<Option<(String, crate::app::AppReceipt)>, crate::memory::MemoryError> {
        Ok(None)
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
