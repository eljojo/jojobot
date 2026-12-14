//! The log-store contract and its fake; never present in production binaries.

use super::*;

mod fake;
pub use fake::InMemoryLog;
pub mod contract;

#[derive(Clone, Copy, Debug)]
pub enum Fault {
    BetweenMembers,
    LostAcknowledgement,
    DelayedCommit,
    CancelledAcknowledgement,
    /// A lost acknowledgement whose next `read_from` fails too.
    LostAcknowledgementUnreadable,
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

/// **A family whose State the writer cannot lend**: every read answers nothing, every write
/// is refused. What a door over a process that lost its writer reads as.
struct Unlent;

impl projection::FamilyLender for Unlent {
    fn lend(&self, _: &mut dyn FnMut(projection::FamilyView<'_>)) -> bool {
        false
    }
}

#[async_trait::async_trait]
impl projection::FamilyPort for Unlent {
    async fn settle(&self) -> Result<(), LogError> {
        Ok(())
    }
    async fn submit(
        &self,
        _: Option<(crate::request::Reservation, String)>,
        _: Vec<projection::Member>,
        _: jiff::Timestamp,
    ) -> Result<(), LogError> {
        Err(LogError::Store("the writer is gone".into()))
    }
}

/// The door to a family over a State that cannot be lent.
pub fn unlent_door(family: &'static str) -> command::Log {
    command::Log::new(std::sync::Arc::new(Unlent), family)
}
