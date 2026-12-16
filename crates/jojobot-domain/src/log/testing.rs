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

impl claims::ClaimsLender for Unlent {
    fn lend(&self, _: &mut dyn FnMut(&claims::State)) -> bool {
        false
    }
}

#[async_trait::async_trait]
impl claims::WritePort for Unlent {
    async fn settle(&self) -> Result<(), crate::memory::MemoryError> {
        Err(match self.unsettled {
            Some(LogError::Indeterminate) => crate::memory::MemoryError::Indeterminate,
            Some(LogError::Conflict) => crate::memory::MemoryError::Conflict,
            _ => crate::memory::MemoryError::Store("the writer is gone".into()),
        })
    }
    async fn submit(
        &self,
        _: Option<(crate::request::Reservation, String)>,
        _: Vec<crate::request::events::LedgerEvent>,
        _: Vec<Event<claims::ClaimEvent>>,
        _: jiff::Timestamp,
    ) -> Result<(), crate::memory::MemoryError> {
        Err(crate::memory::MemoryError::Store(
            "the writer is gone".into(),
        ))
    }
    fn app_attempt(
        &self,
        _: &crate::request::events::AppKey,
    ) -> Result<Option<(String, crate::app::AppReceipt)>, crate::memory::MemoryError> {
        Err(crate::memory::MemoryError::Store(
            "the writer is gone".into(),
        ))
    }
}

/// The request ledger over a log that cannot be settled: every call is a store error.
pub fn unlent_requests() -> crate::request::Ledger {
    crate::request::Ledger::over_log(
        std::sync::Arc::new(Unlent::default()),
        crate::clock::Clock::default(),
    )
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

/// The door to a family over a State that cannot be lent.
pub fn unlent_door(family: &'static str) -> command::Log {
    command::Log::new(std::sync::Arc::new(Unlent::default()), family)
}
