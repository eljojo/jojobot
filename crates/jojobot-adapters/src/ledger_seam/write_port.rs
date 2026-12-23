//! **The writer as the one port a write commits through**, and as the one lender of the
//! State: both reach the seam the writer holds, found at the call. This is the one place that
//! turns the seam's answers into the log's errors.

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

/// The writer opens its seam on its first job, so a handle built at assembly cannot hold the
/// seam. A write that finds none fails.
fn opened(writer: &Writer) -> Result<Arc<Seam>, LogError> {
    writer
        .seam()
        .ok_or_else(|| LogError::Store("the event log is not open on this writer".to_string()))
}

impl FamilyLender for Writer {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.seam().is_some_and(|seam| seam.lend_families(read))
    }

    fn ready(&self) -> bool {
        self.seam().is_some_and(|seam| seam.answers_now())
    }

    fn lend_now(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.seam().is_some_and(|seam| {
            seam.lend_now(read);
            true
        })
    }
}

#[async_trait]
impl FamilyPort for Writer {
    async fn settle(&self) -> Result<(), LogError> {
        let seam = opened(self)?;
        seam.settle().await.map_err(log_error)?;
        seam.settle_claims().await.map_err(log_error)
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
        opened(self)?
            .submit_members(receipt, members, at)
            .await
            .map_err(log_error)
    }
}
