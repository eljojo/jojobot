//! **Teaching served from the event log.** The marks live in the one State the
//! writer's seam holds. A contact or a clear is decided over it, in the writer's
//! queue, and commits as one batch through the seam. After boot nothing reads the
//! old teaching rows (decision log 292).
//!
//! **Boot** finds the marks in the State the log's boot restored. A log with no batch
//! is filled once from the teaching rows, each mark keeping its own source time.

use std::collections::BTreeSet;
use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::log::Position;
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::watch::{End, Operation, Rail, Watched};
use jojobot_domain::session::Sid;
use jojobot_domain::teaching::events::{Prepared, Refused, RunId, State, TeachingEvent};
use jojobot_domain::teaching::{TeachingError, Teachings};

use crate::ledger_log::LedgerError;
use crate::ledger_seam::Seam;
use crate::writer::Writer;

pub mod codec;

/// **The teaching ledger a boot serves.** It is served from the event log. The
/// writer's connection holds the one-writer lock, so a second process cannot
/// start beside this one. The old rows seed the first boot's import. One function for the boot and
/// for the case that boots it with no instance record.
pub async fn serving(
    pool: &sqlx::MySqlPool,
    writer: Writer,
) -> Result<LoggedTeachings, TeachingError> {
    serving_kept(pool, writer).await.map(|(ledger, _)| ledger)
}

/// **The same boot, and the snapshots of the log it serves from.** A boot that
/// found the log empty and imported the old rows covers the import with a
/// snapshot before it returns; the caller runs their loop and stops it at
/// shutdown.
pub async fn serving_kept(
    pool: &sqlx::MySqlPool,
    writer: Writer,
) -> Result<
    (
        LoggedTeachings,
        Arc<crate::snapshot_keeper::ServingSnapshots>,
    ),
    TeachingError,
> {
    // **One boot serves every family**: opening the log opens the writer's seam, and the
    // snapshots count coverage from that boot.
    writer
        .open_ledgers(pool)
        .await
        .map_err(|e| TeachingError::Store(format!("the event log is unavailable: {e}")))?;
    let seam = writer
        .seam()
        .ok_or_else(|| TeachingError::Store("the event log is not open on this writer".into()))?;
    let was_empty = seam.applied() == Some(Position::default());
    let snapshots = Arc::new(crate::snapshot_keeper::ServingSnapshots::of(seam.clone()));
    let marks = import_marks(pool).await?;
    let ledger = LoggedTeachings::over(writer, seam, &marks).await?;
    if was_empty {
        snapshots.after_import().await;
    }
    Ok((ledger, snapshots))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod witness_tests;

/// One stored teaching mark, as the legacy rows hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub sid: Sid,
    pub domain: String,
    pub taught_at: Timestamp,
}

/// TEMPORARY(9.4) `q-94-last-imports-go` the one-way import of pre-log teaching marks, retained
/// until the explicit upgrade support boundary. A time that cannot be read
/// stops the import rather than inventing one.
pub async fn import_marks(pool: &sqlx::MySqlPool) -> Result<Vec<Mark>, TeachingError> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT sid, domain, taught_at FROM session_teaching ORDER BY sid, domain")
            .fetch_all(pool)
            .await
            .map_err(|error| TeachingError::Store(error.to_string()))?;
    rows.into_iter().map(|(sid, domain, taught_at)| {
        let taught_at = taught_at.parse().map_err(|e| TeachingError::Store(format!(
            "the stored teaching time of run {sid:?} for domain {domain:?} is unreadable, so the teaching rows cannot be imported: {e}"
        )))?;
        Ok(Mark { sid: Sid(sid), domain, taught_at })
    }).collect()
}

/// The teaching ledger, answered from the State the writer's seam holds.
#[derive(Clone)]
pub struct LoggedTeachings {
    writer: Writer,
    seam: Arc<Seam>,
    watched: Watched,
}

fn run(sid: &Sid) -> RunId {
    RunId(sid.as_str().to_string())
}

fn refused(error: LedgerError) -> TeachingError {
    match error {
        LedgerError::Indeterminate => TeachingError::Indeterminate,
        LedgerError::Conflict => TeachingError::Conflict,
        other => TeachingError::Store(other.to_string()),
    }
}

impl LoggedTeachings {
    pub fn watched_by(mut self, watched: Watched) -> Self {
        self.watched = watched;
        self
    }

    async fn observed<T>(
        &self,
        operation: Operation,
        future: impl std::future::Future<Output = Result<T, TeachingError>>,
    ) -> Result<T, TeachingError> {
        let started = std::time::Instant::now();
        let result = future.await;
        let end = match &result {
            Ok(_) => End::Ok,
            Err(TeachingError::Refused(_)) => End::Refused,
            Err(_) => End::StoreError,
        };
        self.watched
            .ended(Some(Rail::Teachings), operation, end, started);
        result
    }

    /// The same State and queue as the case's other handles, as in production.
    #[cfg(any(test, feature = "testing"))]
    pub fn on_writer(writer: Writer) -> Self {
        let seam = writer.seam().expect("the writer's log is open");
        Self {
            writer,
            seam,
            watched: Watched::default(),
        }
    }

    /// **Open over a log of its own**, for a case that has no writer's seam.
    #[cfg(any(test, feature = "testing"))]
    pub async fn open(
        log: Arc<dyn jojobot_domain::log::LogStore>,
        marks: &[Mark],
    ) -> Result<Self, TeachingError> {
        let seam = Seam::over(log).await.map_err(refused)?;
        Self::over(Writer::default(), seam, marks).await
    }

    /// Queue the writes on `writer`, beside the other rails of a case.
    #[cfg(any(test, feature = "testing"))]
    pub fn with_writer(mut self, writer: Writer) -> Self {
        self.writer = writer;
        self
    }

    /// Serve from `seam`. When its log holds no batch, append `marks` as the first one, in
    /// `(sid, domain)` order, each with its own `taught_at`.
    async fn over(writer: Writer, seam: Arc<Seam>, marks: &[Mark]) -> Result<Self, TeachingError> {
        let this = Self {
            writer,
            seam,
            watched: Watched::default(),
        };
        if this.seam.applied() == Some(Position::default()) && !marks.is_empty() {
            let mut marks = marks.to_vec();
            marks.sort_by(|a, b| (&a.sid, &a.domain).cmp(&(&b.sid, &b.domain)));
            let at = marks.iter().map(|mark| mark.taught_at).max();
            let events = marks
                .into_iter()
                .map(|mark| TeachingEvent::Recorded {
                    run: run(&mark.sid),
                    domain: mark.domain,
                    taught_at: mark.taught_at,
                })
                .collect();
            this.write(at, |_| Ok(Prepared { events, answer: () }))
                .await?;
        }
        Ok(this)
    }

    async fn select(
        &self,
        sid: &Sid,
        domains: &[String],
        select: jojobot_domain::teaching::ContactSelection,
        at: Timestamp,
    ) -> Result<BTreeSet<String>, TeachingError> {
        let (run, domains) = (run(sid), domains.to_vec());
        let untaught: Option<BTreeSet<String>> = self.seam.read_teaching(|state| {
            let untaught = domains.iter().filter(|d| !state.has_contact(&run, d));
            untaught.cloned().collect()
        });
        let select = match untaught {
            Some(untaught) => {
                // **A selection that keeps nothing writes nothing**, so it does not wait
                // behind an unrelated write on the shared writer.
                let kept = select(&untaught);
                if kept.is_empty() {
                    return Ok(kept);
                }
                // Another call may teach a kept domain before the writer admits this one, so
                // the choice stands only over the same candidates.
                Box::new(move |current: &BTreeSet<String>| {
                    if *current == untaught {
                        kept.clone()
                    } else {
                        select(current)
                    }
                })
            }
            None => select,
        };
        self.write(Some(at), move |state| {
            state.select_contacts(&run, &domains, select, at)
        })
        .await
    }

    /// **Decide over the State and append what was decided**, in the writer's queue. The
    /// request id of the call stays with the call: teaching never spends it. A write with no
    /// time of its own is dated by the last mark applied to the State it is decided over.
    async fn write<T: Send + 'static>(
        &self,
        at: Option<Timestamp>,
        prepare: impl FnOnce(&State) -> Result<Prepared<T>, Refused> + Send + 'static,
    ) -> Result<T, TeachingError> {
        let seam = self.seam.clone();
        self.writer
            .run(async move {
                seam.settle().await.map_err(refused)?;
                let (last, prepared) = seam
                    .read_teaching(|state| {
                        let last = state.history().last().map(|(_, _, at)| *at);
                        (last, prepare(state))
                    })
                    .ok_or(TeachingError::Indeterminate)?;
                let at = at.or(last).unwrap_or_default();
                let prepared =
                    prepared.map_err(|refusal| TeachingError::Refused(refusal.to_string()))?;
                if !prepared.events.is_empty() {
                    let members = prepared.events.into_iter().map(Member::Teaching).collect();
                    seam.submit_members(None, members, at)
                        .await
                        .map_err(refused)?;
                }
                Ok(prepared.answer)
            })
            .await
    }
}

#[async_trait::async_trait]
impl Teachings for LoggedTeachings {
    async fn first_contact(
        &self,
        sid: &Sid,
        domain: &str,
        at: Timestamp,
    ) -> Result<bool, TeachingError> {
        self.observed(Operation::FirstContact, async {
            // **A pair already held writes nothing**, so it does not wait behind an unrelated
            // write on the shared writer.
            if self
                .seam
                .read_teaching(|state| state.has_contact(&run(sid), domain))
                == Some(true)
            {
                return Ok(false);
            }
            let (run, domain) = (run(sid), domain.to_string());
            self.write(Some(at), move |state| {
                state.first_contact(&run, &domain, at)
            })
            .await
        })
        .await
    }

    async fn first_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        at: Timestamp,
    ) -> Result<BTreeSet<String>, TeachingError> {
        self.observed(
            Operation::FirstContacts,
            self.select(sid, domains, Box::new(|untaught| untaught.clone()), at),
        )
        .await
    }

    async fn select_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        select: jojobot_domain::teaching::ContactSelection,
        at: Timestamp,
    ) -> Result<BTreeSet<String>, TeachingError> {
        self.observed(
            Operation::SelectContacts,
            self.select(sid, domains, select, at),
        )
        .await
    }

    async fn has_contact(&self, sid: &Sid, domain: &str) -> Result<bool, TeachingError> {
        self.observed(Operation::HasContact, async {
            self.seam
                .read_teaching(|state| state.has_contact(&run(sid), domain))
                .ok_or(TeachingError::Indeterminate)
        })
        .await
    }

    async fn forget(&self, sid: &Sid) -> Result<(), TeachingError> {
        self.observed(Operation::Forget, async {
            let run = run(sid);
            self.write(None, move |state| Ok(state.forget(&run))).await
        })
        .await
    }

    async fn taught(&self) -> Result<Option<Vec<(Sid, String)>>, TeachingError> {
        self.observed(Operation::Taught, async {
            self.seam
                .read_teaching(|state| {
                    state
                        .taught()
                        .map(|(run, domain)| (Sid(run.0.clone()), domain.clone()))
                        .collect()
                })
                .map(Some)
                .ok_or(TeachingError::Indeterminate)
        })
        .await
    }
}
