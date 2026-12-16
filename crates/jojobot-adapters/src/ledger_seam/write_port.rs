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
use crate::writer::Writer;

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

#[async_trait]
impl FamilyPort for Seam {
    async fn settle(&self) -> Result<(), LogError> {
        self.settle().await.map_err(log_error)?;
        self.settle_claims().await.map_err(log_error)
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), LogError> {
        self.submit_members(receipt, members, at)
            .await
            .map_err(log_error)
    }
}

/// **The port of a writer is the seam it holds, found at the call.** The writer opens its
/// seam on its first job, so a handle built at assembly cannot hold the seam. A write that
/// finds none fails and never falls back to the old tables.
fn opened(writer: &Writer) -> Result<Arc<Seam>, LogError> {
    writer
        .seam()
        .ok_or_else(|| LogError::Store("the event log is not open on this writer".to_string()))
}

impl FamilyLender for Writer {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.seam().is_some_and(|seam| seam.lend(read))
    }
}

#[async_trait]
impl FamilyPort for Writer {
    async fn settle(&self) -> Result<(), LogError> {
        FamilyPort::settle(&*opened(self)?).await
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
        FamilyPort::submit(&*opened(self)?, receipt, members, at).await
    }
}
