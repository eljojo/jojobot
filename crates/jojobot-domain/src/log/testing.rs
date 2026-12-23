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

/// A claims State on its own, for a case of the claims alone: the other families are empty.
impl projection::FamilyLender for std::sync::Mutex<claims::State> {
    fn lend(&self, read: &mut dyn FnMut(projection::FamilyView<'_>)) -> bool {
        read(projection::FamilyView {
            teaching: &Default::default(),
            ledger: &Default::default(),
            claims: &self.lock().expect("the State is not poisoned"),
            mail: &Default::default(),
            sessions: &Default::default(),
            working_on_writers: &Default::default(),
            position: Position(0),
        });
        true
    }
}

/// **A family whose State the writer cannot lend**: every read answers nothing, every write
/// is refused. What a door over a process that lost its writer reads as.
#[derive(Default)]
struct Unlent {
    /// What settling the log answers, when it answers an error.
    unsettled: Option<LogError>,
}

impl projection::FamilyLender for Unlent {
    fn lend(&self, _: &mut dyn FnMut(projection::FamilyView<'_>)) -> bool {
        false
    }
}

#[async_trait::async_trait]
impl projection::FamilyPort for Unlent {
    async fn settle(&self) -> Result<(), LogError> {
        self.unsettled.clone().map_or(Ok(()), Err)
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

/// The request ledger over a log that cannot be settled: every call is a store error.
pub fn unlent_requests() -> crate::request::Ledger {
    unsettled_requests(LogError::Store("the writer is gone".into()))
}

/// The request ledger over a log whose settling answers `error`.
pub fn unsettled_requests(error: LogError) -> crate::request::Ledger {
    crate::request::Ledger::over_log(
        std::sync::Arc::new(Unlent {
            unsettled: Some(error),
        }),
        crate::clock::Clock::default(),
    )
}

/// The memory writes over a log whose settling answers `error`.
pub fn unsettled_writes(error: LogError) -> claims::Writes {
    claims::Writes::over_log(
        std::sync::Arc::new(Unlent {
            unsettled: Some(error),
        }),
        crate::clock::Clock::default(),
    )
}

/// The mail handle over a log whose settling answers `error`.
pub fn unsettled_mail(error: LogError) -> mail::Mail {
    mail::Mail::over_log(
        std::sync::Arc::new(Unlent {
            unsettled: Some(error),
        }),
        crate::clock::Clock::default(),
    )
}

/// The mail handle over a State that cannot be lent.
pub fn unlent_mail() -> mail::Mail {
    mail::Mail::over_log(
        std::sync::Arc::new(Unlent::default()),
        crate::clock::Clock::default(),
    )
}

/// The sessions handle over a State that cannot be lent.
pub fn unlent_sessions() -> sessions::Sessions {
    sessions::Sessions::over_log(std::sync::Arc::new(Unlent::default()))
}
