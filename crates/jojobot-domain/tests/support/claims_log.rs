use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, Reads, State, Writes, import};
use jojobot_domain::log::projection::{Keeper, Member};
use jojobot_domain::log::testing::Unlogged;

pub struct World {
    port: Arc<Unlogged>,
    pub writes: Writes,
    pub reads: Reads,
}

impl World {
    pub async fn new() -> Self {
        let port = Arc::new(Unlogged::default());
        let world = Self {
            writes: Writes::over_log(port.clone(), Clock::Real),
            reads: Reads::new(port.clone()),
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
                events.into_iter().map(Member::Claims).collect(),
                jiff::Timestamp::now(),
            )
            .await
            .unwrap();
    }
}
