//! **The seam as the one port a write commits through.** A write borrows the State the seam
//! holds, settles it when an earlier commit's outcome was not known, and submits its batch;
//! this is the one place that turns the seam's answers into the log's errors.

use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::log::LogError;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::request::Reservation;

use super::Seam;
use crate::ledger_log::LedgerError;

fn log_error(error: LedgerError) -> LogError {
    match error {
        LedgerError::Indeterminate => LogError::Indeterminate,
        LedgerError::Conflict => LogError::Conflict,
        LedgerError::Refused(reason) => LogError::Refused(reason),
        other => LogError::Store(other.to_string()),
    }
}

impl FamilyLender for Seam {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.lend_families(&mut |state, position| read(state.family_view(position)))
    }
}

/// A seam, as the port a write commits through.
pub(crate) struct SeamPort(pub(crate) Arc<Seam>);

impl FamilyLender for SeamPort {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.0.lend(read)
    }
}

#[async_trait]
impl FamilyPort for SeamPort {
    async fn settle(&self) -> Result<(), LogError> {
        self.0.settle().await.map_err(log_error)?;
        self.0.settle_claims().await.map_err(log_error)
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), LogError> {
        self.0
            .submit_members(receipt, members, at)
            .await
            .map_err(log_error)
    }
}

/// **The port over a writer's ledgers, found at the call.** The writer opens its seam on
/// its first job, so a handle built at assembly cannot hold the seam; this holds the
/// writer and looks the seam up each time. A write that finds none fails and never falls
/// back to the old tables.
pub(crate) struct WriterPort(pub(crate) crate::writer::Writer);

impl WriterPort {
    fn seam(&self) -> Result<SeamPort, LogError> {
        self.0
            .seam()
            .map(SeamPort)
            .ok_or_else(|| LogError::Store("the event log is not open on this writer".to_string()))
    }
}

impl FamilyLender for WriterPort {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.0.seam().is_some_and(|seam| seam.lend(read))
    }
}

#[async_trait]
impl FamilyPort for WriterPort {
    async fn settle(&self) -> Result<(), LogError> {
        self.seam()?.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        true
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), LogError> {
        self.seam()?.submit(receipt, members, at).await
    }
}
