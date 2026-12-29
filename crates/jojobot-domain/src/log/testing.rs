//! The log-store contract and its fake; never present in production binaries.

use super::*;

mod fake;
pub use fake::InMemoryLog;
pub mod contract;
mod kinds;
pub use kinds::kind_object_events;

#[derive(Clone, Copy, Debug)]
pub enum Fault {
    BetweenMembers,
    LostAcknowledgement,
    DelayedCommit,
    CancelledAcknowledgement,
    /// The batch lands, its acknowledgement is lost and the store gives no fence, so the
    /// append cannot say what became of it. The next read of the log can.
    LandedWithNoFence,
}

/// Fault controls belong to a test harness, not to the durable port. A real
/// backend implements these using its fault injector and terminal-fence protocol.
#[async_trait::async_trait]
pub trait FaultLog: LogStore {
    async fn inject(&self, fault: Fault);
    async fn acknowledgement_pending(&self);
    async fn finish_delayed(&self, commit: bool);
    async fn restart(&self);
}

/// **A memory of one process with no log beneath it**: what a case submits is applied to it.
#[derive(Default)]
pub struct Unlogged(pub std::sync::Mutex<std::sync::Arc<projection::Memory>>);

impl Unlogged {
    /// The memory that holds `claims` and nothing else.
    pub fn of(claims: claims::State) -> Self {
        Self(std::sync::Mutex::new(std::sync::Arc::new(
            projection::Memory {
                claims,
                ..Default::default()
            },
        )))
    }

    /// Change the claims in place.
    pub fn change<T>(&self, change: impl FnOnce(&mut claims::State) -> T) -> T {
        let mut held = self.0.lock().expect("the memory is not poisoned");
        change(&mut std::sync::Arc::make_mut(&mut held).claims)
    }
}

#[async_trait::async_trait]
impl projection::Keeper for Unlogged {
    fn now(&self) -> std::sync::Arc<projection::Memory> {
        self.0.lock().expect("the memory is not poisoned").clone()
    }

    fn queued(&self, work: projection::Work) -> projection::Work {
        work
    }

    async fn submit(
        &self,
        members: Vec<projection::Member>,
        _: jiff::Timestamp,
    ) -> Result<(), LogError> {
        let mut held = self.0.lock().expect("the memory is not poisoned");
        let memory = std::sync::Arc::make_mut(&mut held);
        for member in &members {
            let next = Position(memory.position.0 + 1);
            memory
                .apply(member, next)
                .expect("the memory takes the event");
        }
        Ok(())
    }
}
