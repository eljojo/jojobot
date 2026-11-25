//! **The capture job's admission**, run inside a writer job over the claims
//! State the writer's seam holds. In order: the held State is caught up to the
//! log, the verb's builder fills the request from that State, the verb's measure
//! renders the sizes from that same State, and [`prepare`] decides. What it
//! admits is added to the open transaction's batch ([`sql::emit`]) and applied
//! to the State when the commit is acknowledged.
//!
//! **Nothing is measured or read before the job and taken again inside it.** The
//! one writer serialises every write, so the State read here is the State the
//! batch is staged against.
//!
//! Callers are the capture verb's port and, through it, the overlay on a
//! supplied record: that overlay is a capture and takes this path.

// The port that calls the job lands in the next commit of 9.3.3-d; until then only
// its cases do, and what the job calls (`sql::emit`, `Seam::read_claims`) is live
// through it.
#![allow(dead_code)]

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::capture_write::{self, StateView};
use jojobot_domain::log::claims::job::{self, CaptureJob};
use jojobot_domain::log::claims::{CaptureRequest, ClaimEvent, Declined, Refusal, State};
use jojobot_domain::log::{RecordId, RunId};
use jojobot_domain::memory::{MemoryError, NewFact, types::DeclaredType};

use crate::ledger_seam::Seam;
use crate::writer::sql;

pub(crate) use jojobot_domain::log::claims::capture_write::{Build, Measure, RequestBoot};

/// The seam's State, read in place: the view the shared decision reads through.
impl StateView for Seam {
    fn view<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        Ok(self.read_claims(read))
    }
}

/// What the job admitted: the request as it was decided and the events that
/// were added to the transaction's batch.
pub(crate) struct Admission {
    /// The record the capture created.
    pub record: RecordId,
    pub request: CaptureRequest,
    pub events: Vec<Event<ClaimEvent>>,
    /// **The place each claim's write holds in the log of its claim**, worked out
    /// from the State the decision was made on: the first write of a new claim,
    /// the next one of a claim the batch revises. The rows take their places from
    /// here and count nothing.
    pub places: std::collections::BTreeMap<RecordId, i64>,
}

fn store(why: impl std::fmt::Display) -> MemoryError {
    MemoryError::Store(why.to_string())
}

/// **Decide one capture over the held State and add what it admits to the open
/// transaction's batch.** A refusal adds nothing. `at` stamps the events.
pub(crate) async fn admit(
    seam: &Arc<Seam>,
    build: Build<'_>,
    measure: Measure<'_>,
    boot_floor: Option<Arc<RequestBoot>>,
    run_bots: Option<Arc<job::RunBotsMeasure>>,
    at: Timestamp,
) -> Result<Result<Admission, Declined>, MemoryError> {
    let request = request_of(seam, build, measure, boot_floor, run_bots, at).await?;
    decide(seam, request, at)
}

/// **The places the writes of `events` hold in the log of their claims**, read from
/// the State the decision was made on, which the events have not yet reached.
pub(crate) fn places_of(
    seam: &Arc<Seam>,
    events: &[Event<ClaimEvent>],
) -> std::collections::BTreeMap<RecordId, i64> {
    seam.read_claims(|state| {
        let held = |record: &RecordId| {
            state
                .record(record)
                .map_or(0, |held| held.history.len() as i64)
        };
        let mut places = std::collections::BTreeMap::new();
        for event in events {
            match &event.payload {
                ClaimEvent::RecordCreated { record, .. } => {
                    places.insert(record.clone(), 1);
                }
                ClaimEvent::RecordRevised { record, .. } => {
                    places.insert(record.clone(), held(record) + 1);
                }
                ClaimEvent::FieldWritten { record, .. } => {
                    places.entry(record.clone()).or_insert_with(|| held(record));
                }
                _ => {}
            }
        }
        places
    })
}

/// **Decide a request filled by [`request_of`]** and stage what it admits.
pub(crate) fn decide(
    seam: &Arc<Seam>,
    request: CaptureRequest,
    at: Timestamp,
) -> Result<Result<Admission, Declined>, MemoryError> {
    let admitted = match capture_write::decide(seam.as_ref(), request, at)? {
        Ok(admitted) => admitted,
        Err(declined) => return Ok(Err(declined)),
    };
    sql::emit(admitted.events.clone()).map_err(store)?;
    let places = places_of(seam, &admitted.events);
    Ok(Ok(Admission {
        record: admitted.record,
        request: admitted.request,
        events: admitted.events,
        places,
    }))
}

/// **The request of a capture, filled from the held State**: the subject, the door,
/// the sizes, the boot and the runs, for a write made at `at`.
pub(crate) async fn request_of(
    seam: &Arc<Seam>,
    build: Build<'_>,
    measure: Measure<'_>,
    boot_floor: Option<Arc<RequestBoot>>,
    run_bots: Option<Arc<job::RunBotsMeasure>>,
    at: Timestamp,
) -> Result<CaptureRequest, MemoryError> {
    seam.settle().await.map_err(store)?;
    seam.settle_claims().await.map_err(store)?;
    capture_write::request_of(seam.as_ref(), build, measure, boot_floor, run_bots, at).await
}

/// **What a decision staged**: the events added to the transaction's batch and the
/// place each claim's write holds in the log of its claim.
pub(crate) struct Staged {
    pub events: Vec<Event<ClaimEvent>>,
    /// **The place each claim's write holds in the log of its claim**, worked out
    /// from the State the decision was made on: the first write of a new claim,
    /// the next one of a claim the batch revises. The rows take their places from
    /// here and count nothing.
    pub places: std::collections::BTreeMap<RecordId, i64>,
}

/// **Decide over the held State and add what it admits to the open transaction's
/// batch.** `decide` is the rule: it answers the events and the day a claim the
/// batch must write is dated. A refusal adds nothing and is answered from the
/// State that refused, before it can move.
pub(crate) fn stage(
    seam: &Arc<Seam>,
    actor: &jojobot_domain::actor::Actor,
    run: Option<RunId>,
    at: Timestamp,
    decide: impl FnOnce(
        &State,
        &[DeclaredType],
    ) -> Result<(Vec<ClaimEvent>, jiff::civil::Date), Box<Refusal>>,
) -> Result<Result<Staged, Declined>, MemoryError> {
    let staged = match capture_write::stage(seam.as_ref(), actor, run, at, decide)? {
        Ok(staged) => staged,
        Err(declined) => return Ok(Err(declined)),
    };
    sql::emit(staged.events.clone()).map_err(store)?;
    let places = places_of(seam, &staged.events);
    Ok(Ok(Staged {
        events: staged.events,
        places,
    }))
}

/// **The request to capture `fact` with the job its call carries**: the door is
/// filled from the held State, the sizes are rendered from it, and the claim is
/// written under a fresh record.
pub(crate) async fn request_of_fact(
    seam: &Arc<Seam>,
    fact: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<CaptureRequest, MemoryError> {
    seam.settle().await.map_err(store)?;
    seam.settle_claims().await.map_err(store)?;
    capture_write::request_of_fact(seam.as_ref(), fact, job, at).await
}

/// **Decide the capture of `fact` with the job its call carries.** A call that
/// carries none is decided under the job `DoltMemory::jobless_for` builds, so every
/// capture is decided here and no claim row is written for it.
pub(crate) async fn admit_fact(
    seam: &Arc<Seam>,
    fact: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Result<Admission, Declined>, MemoryError> {
    let request = request_of_fact(seam, fact, job, at).await?;
    decide(seam, request, at)
}

#[cfg(test)]
mod tests;
