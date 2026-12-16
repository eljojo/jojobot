use std::sync::{Arc, Mutex};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{ClaimEvent, Reads, State, Writes, import};
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::log::{Event, LogError};
use jojobot_domain::request::Reservation;

struct Port {
    state: Mutex<State>,
}

impl FamilyLender for Port {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.state.lend(read)
    }
}

#[async_trait::async_trait]
impl FamilyPort for Port {
    async fn settle(&self) -> Result<(), LogError> {
        Ok(())
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        _at: jiff::Timestamp,
    ) -> Result<(), LogError> {
        assert!(receipt.is_none(), "these cases write claims only");
        // The events are applied straight to the State: this isolated port holds no
        // encoded log, so the cases read exactly what the State folds from the events.
        let mut state = self.state.lock().unwrap();
        for member in &members {
            let Member::Claims(event) = member else {
                panic!("these cases write claims only");
            };
            state.apply(event);
        }
        Ok(())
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
            .submit(
                None,
                events.into_iter().map(Member::Claims).collect(),
                jiff::Timestamp::now(),
            )
            .await
            .unwrap();
    }
}
