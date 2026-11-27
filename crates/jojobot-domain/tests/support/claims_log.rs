use std::sync::{Arc, Mutex};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, Reads, State, WritePort, Writes, import};
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{Append, BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::LedgerEvent;

struct Port {
    state: Mutex<State>,
    log: InMemoryLog,
    head: tokio::sync::Mutex<Position>,
}

impl ClaimsLender for Port {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        read(&self.state.lock().unwrap());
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
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        assert!(receipt.is_none() && ledger.is_empty(), "these cases write claims only");
        let mut head = self.head.lock().await;
        let batch = SealedBatch::seal(
            BatchId(format!("claims-{}", head.0)),
            *head,
            at,
            1,
            claims.iter().map(|event| serde_json::to_vec(event).unwrap()).collect(),
        )
        .unwrap();
        match self.log.append(*head, &batch).await.unwrap() {
            Append::Committed(range) => *head = range.last,
            other => panic!("the isolated log did not commit: {other:?}"),
        }
        let mut state = self.state.lock().unwrap();
        for bytes in batch.members() {
            let event: Event<ClaimEvent> = serde_json::from_slice(bytes).unwrap();
            state.apply(&event);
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
            log: InMemoryLog::default(),
            head: tokio::sync::Mutex::new(Position(0)),
        });
        let world = Self {
            writes: Writes::over_log(port.clone(), Clock::Real),
            reads: Reads::new(port.clone(), Arc::new(|| Ok(()))),
            port,
        };
        let events = import::reconcile_kinds(&State::default(), &jojobot_domain::memory::kinds::SHIPPED, &[]);
        world.append(events).await;
        world
    }

    pub async fn append(&self, events: Vec<Event<ClaimEvent>>) {
        self.port.submit(None, Vec::new(), events, jiff::Timestamp::now()).await.unwrap();
    }

}
