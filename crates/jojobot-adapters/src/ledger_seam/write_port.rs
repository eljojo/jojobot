//! **The seam as the port a write body commits through.** A body in
//! [`Writes`](jojobot_domain::log::claims::Writes) reads the State the seam holds,
//! settles it when an earlier commit's outcome was not known, and submits its batch;
//! this is the one place that turns the seam's answers into the memory errors a
//! caller already handles.

use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, State, WritePort};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::LedgerEvent;

use super::Seam;
use crate::ledger_log::LedgerError;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};

fn log_error(error: LedgerError) -> jojobot_domain::log::LogError {
    match error {
        LedgerError::Indeterminate => jojobot_domain::log::LogError::Indeterminate,
        LedgerError::Conflict => jojobot_domain::log::LogError::Conflict,
        LedgerError::Refused(reason) => jojobot_domain::log::LogError::Refused(reason),
        other => jojobot_domain::log::LogError::Store(other.to_string()),
    }
}

/// A seam, as the port a write commits through.
pub(crate) struct SeamPort(pub(crate) Arc<Seam>);

impl FamilyLender for SeamPort {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.0
            .lend_families(&mut |state, position| read(state.family_view(position)))
    }
}

#[async_trait]
impl FamilyPort for SeamPort {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.0.settle().await.map_err(log_error)?;
        self.0.settle_claims().await.map_err(log_error)
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.0
            .submit_members(receipt, Vec::new(), Vec::new(), members, at)
            .await
            .map_err(log_error)
    }
}

impl ClaimsLender for SeamPort {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        self.0.lend(read)
    }
}

/// **A ledger error as the memory error a caller handles**: an append whose outcome
/// is not known is indeterminate and one the log moved under is a conflict; the rest
/// is the store.
#[allow(dead_code)]
fn memory_error(error: LedgerError) -> MemoryError {
    match error {
        LedgerError::Indeterminate => MemoryError::Indeterminate,
        LedgerError::Conflict => MemoryError::Conflict,
        other => MemoryError::Store(other.to_string()),
    }
}

#[async_trait]
impl WritePort for SeamPort {
    fn read_ledger(&self, read: &mut dyn FnMut(&jojobot_domain::request::events::State)) -> bool {
        self.0.read(read);
        true
    }

    async fn settle(&self) -> Result<(), MemoryError> {
        self.0.settle().await.map_err(memory_error)?;
        self.0.settle_claims().await.map_err(memory_error)
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), MemoryError> {
        self.0
            .submit_with(receipt, ledger, claims, at)
            .await
            .map_err(memory_error)
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        let held = self.0.read(|ledger| ledger.app(key).cloned());
        held.map(|attempt| {
            serde_json::from_str(&attempt.landed)
                .map(|receipt| (attempt.digest, receipt))
                .map_err(|_| MemoryError::Store("an app write's receipt cannot be read".into()))
        })
        .transpose()
    }
}

/// **The port over a writer's ledgers, found at the call.** The writer opens its seam on
/// its first job, so a handle built at assembly cannot hold the seam; this holds the
/// writer and looks the seam up each time. A write that finds none fails and never falls
/// back to the old tables.
pub(crate) struct WriterPort(pub(crate) crate::writer::Writer);

impl FamilyLender for WriterPort {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.0.seam().is_some_and(|seam| {
            seam.lend_families(&mut |state, position| read(state.family_view(position)))
        })
    }
}

#[async_trait]
impl FamilyPort for WriterPort {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        let port = self
            .seam()
            .map_err(|error| jojobot_domain::log::LogError::Store(error.to_string()))?;
        FamilyPort::settle(&port).await
    }

    fn needs_the_writer(&self) -> bool {
        true
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        let port = self
            .seam()
            .map_err(|error| jojobot_domain::log::LogError::Store(error.to_string()))?;
        FamilyPort::submit(&port, receipt, members, at).await
    }
}

impl WriterPort {
    fn seam(&self) -> Result<SeamPort, MemoryError> {
        self.0.seam().map(SeamPort).ok_or_else(|| {
            MemoryError::Store("the event log is not open on this writer".to_string())
        })
    }
}

impl ClaimsLender for WriterPort {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        self.0.seam().is_some_and(|seam| seam.lend(read))
    }
}

#[async_trait]
impl WritePort for WriterPort {
    fn read_ledger(&self, read: &mut dyn FnMut(&jojobot_domain::request::events::State)) -> bool {
        self.0.seam().is_some_and(|seam| {
            seam.read(read);
            true
        })
    }

    async fn settle(&self) -> Result<(), MemoryError> {
        WritePort::settle(&self.seam()?).await
    }

    fn needs_the_writer(&self) -> bool {
        true
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), MemoryError> {
        WritePort::submit(&self.seam()?, receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.seam()?.app_attempt(key)
    }
}
