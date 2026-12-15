use std::sync::{Arc, Mutex};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{
    ClaimEvent, ClaimsLender, Reads, State, WritePort, Writes, import,
};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::LedgerEvent;

struct Port {
    state: Mutex<State>,
}

impl ClaimsLender for Port {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        read(&self.state.lock().unwrap());
        true
    }
}

impl jojobot_domain::log::projection::FamilyLender for Port {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        let claims = self.state.lock().unwrap();
        // This fixture appends claims alone, so its other families stay empty.
        read(jojobot_domain::log::projection::FamilyView {
            claims: &claims.clone().into(),
            mail: &Default::default(),
            sessions: &Default::default(),
            position: jojobot_domain::log::Position(0),
        });
        true
    }
}

#[async_trait::async_trait]
impl WritePort for Port {
    async fn settle(&self) -> Result<(), MemoryError> {
        Ok(())
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        _at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        assert!(
            receipt.is_none() && ledger.is_empty(),
            "these cases write claims only"
        );
        // The events are applied straight to the State: this isolated port holds no
        // encoded log, so the cases read exactly what the State folds from the events.
        let mut state = self.state.lock().unwrap();
        for event in &claims {
            state.apply(event);
        }
        Ok(())
    }

    fn app_attempt(
        &self,
        _key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        Ok(None)
    }
}

pub struct World {
    port: Arc<Port>,
    pub writes: Writes,
    pub reads: Reads,
}

impl World {
    pub async fn new() -> Self {
        let port = Arc::new(Port {
            state: Mutex::new(State::default()),
        });
        let world = Self {
            writes: Writes::over_log(port.clone(), Clock::Real),
            reads: Reads::new(port.clone(), Arc::new(|| Ok(()))),
            port,
        };
        let events = import::reconcile_kinds(
            &State::default(),
            &jojobot_domain::memory::kinds::SHIPPED,
            &[],
        );
        world.append(events).await;
        world
    }

    pub async fn append(&self, events: Vec<Event<ClaimEvent>>) {
        self.port
            .submit(None, Vec::new(), events, jiff::Timestamp::now())
            .await
            .unwrap();
    }
}
