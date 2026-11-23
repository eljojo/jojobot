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
use jojobot_domain::log::claims::job::{self, CaptureJob};
use jojobot_domain::log::claims::{
    CaptureRequest, ClaimEvent, Declined, Measures, Refusal, Route, State, prepare,
};
use jojobot_domain::log::{RecordId, RunId};
use jojobot_domain::memory::{MemoryError, NewFact, types::DeclaredType};

use crate::ledger_seam::Seam;
use crate::writer::sql;

/// Fills the request from the held State: the subject, the draft, and the door
/// (owned keys from the declarations, the app's revocation, the runs and the
/// ageing). Pure: it reads the State it is given and nothing else.
pub(crate) type Build<'a> =
    Box<dyn FnOnce(&State, &[DeclaredType]) -> Result<CaptureRequest, MemoryError> + Send + 'a>;

/// Renders the sizes of the request as an answer would carry them. Pure.
pub(crate) type Measure<'a> = Box<dyn Fn(&State, &CaptureRequest) -> Measures + Send + 'a>;

/// The boot render of one claim, asked with the request it belongs to.
pub(crate) type RequestBoot = dyn Fn(
        &CaptureRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Option<jojobot_domain::log::claims::BootFloor>> + Send,
        >,
    > + Send
    + Sync;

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

/// **The actor of a write that names no bot**: the store's capture with no job and no
/// writer bot is decided under it, and a run that belongs to a bot then names the bot.
pub(crate) const BOTLESS_ACTOR: &str = "jojobot";

/// **Decide a request filled by [`request_of`]** and stage what it admits.
pub(crate) fn decide(
    seam: &Arc<Seam>,
    request: CaptureRequest,
    at: Timestamp,
) -> Result<Result<Admission, Declined>, MemoryError> {
    // **A bot's write is filed under the id the bot is filed under**, which a
    // rename never changes (rule 268), and never under the handle it wore.
    // **A write that names no bot is the bot's of its run**, when the run belongs
    // to one: a reader that holds no sessions then tells whose claim it was.
    let actor = seam.read_claims(|state| {
        // A bot is named by the id it is filed under or by a handle.
        let filed = |bot: &jojobot_domain::memory::EntityId| {
            let id = jojobot_domain::log::ObjectId(bot.0.clone());
            let object = match state.object(&id) {
                Some(_) => Some(state.survivor(&id).clone()),
                None => state.resolve(bot.as_str()).cloned(),
            };
            object.map(|object| {
                jojobot_domain::actor::Actor::Bot(jojobot_domain::memory::EntityId(object.0))
            })
        };
        match &request.door.actor {
            jojobot_domain::actor::Actor::Bot(bot) => {
                filed(bot).unwrap_or_else(|| request.door.actor.clone())
            }
            jojobot_domain::actor::Actor::App(_) => request.door.actor.clone(),
            // **Only the actor of a verb that names no bot takes the bot of its run.**
            // An engine record written inside a bot's run (a first claim, a
            // companion claim) stays the engine's own: filing it under the bot
            // would make that bot its first writer for good.
            jojobot_domain::actor::Actor::System(who) if who == BOTLESS_ACTOR => request
                .door
                .run
                .as_ref()
                .and_then(|run| request.door.runs.get(run))
                .and_then(filed)
                .unwrap_or_else(|| request.door.actor.clone()),
            other => other.clone(),
        }
    });
    let staged = match stage(
        seam,
        &actor,
        request.door.run.clone(),
        at,
        |state, declared| {
            Ok((
                prepare(state, declared, &request)?,
                request.draft.recorded_at,
            ))
        },
    )? {
        Ok(staged) => staged,
        Err(declined) => return Ok(Err(declined)),
    };
    Ok(Ok(Admission {
        record: request.record.clone(),
        request,
        events: staged.events,
        places: staged.places,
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
    let mut request = seam.read_claims(|state| {
        let declared = state.declared_types();
        let mut request = build(state, &declared)?;
        // **The claim is prepared at this write's moment**, so the rule that
        // decides it hands the State a claim that already has one.
        request.draft.moment = Some(at);
        request.door.measures = measure(state, &request);
        Ok::<_, MemoryError>(request)
    })?;
    // **The boot is rendered only for a write that could make it heavier.** The
    // one writer lets no write land between this render and the decision below, so
    // the render sees what the State holds. A boot that cannot be read passes.
    // TEMPORARY(9.3.5): the boot renders from the State then, and this goes.
    if request.could_grow_the_boot_floor()
        && let Some(boot_floor) = &boot_floor
    {
        request.door.measures.boot_floor = boot_floor(&request).await;
    }
    // **Which bot each run belongs to is asked of a write that could be a thought,
    // and of a write made in a run that names no bot**, for the runs that first
    // wrote the claims on its subject and the run it is written in.
    // TEMPORARY(9.3.7): sessions reach the log then.
    let names_no_bot = request.door.run.is_some()
        && !matches!(
            request.door.actor,
            jojobot_domain::actor::Actor::Bot(_) | jojobot_domain::actor::Actor::App(_)
        );
    if (request.could_be_a_thought() || names_no_bot)
        && let Some(run_bots) = &run_bots
    {
        let mut runs = seam.read_claims(|state| state.first_runs_on(&request.subject));
        runs.extend(request.door.run.clone());
        if !runs.is_empty() {
            request.door.runs = run_bots(runs.into_iter().collect()).await?;
        }
    }
    Ok(request)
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
    let decided = seam.read_claims(|state| {
        let declared = state.declared_types();
        match decide(state, &declared) {
            // **A write that changes the spec of a bot request carries its number
            // when it is admitted**, so the rows written for it include the number
            // too. The seam leaves a batch alone that holds its own.
            Ok((mut admitted, recorded_at)) => {
                let numbers = state.generation_events(
                    &admitted,
                    &declared,
                    recorded_at,
                    jojobot_domain::log::claims::job::fresh_record,
                );
                admitted.extend(numbers);
                let held = |record: &RecordId| {
                    state
                        .record(record)
                        .map_or(0, |held| held.history.len() as i64)
                };
                let mut places = std::collections::BTreeMap::new();
                for payload in &admitted {
                    match payload {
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
                Ok((admitted, places))
            }
            Err(refusal) => Err((*refusal).declined(state)),
        }
    });
    let (admitted, places) = match decided {
        Ok(decided) => decided,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let events: Vec<Event<ClaimEvent>> = admitted
        .into_iter()
        .map(|mut payload| {
            // **A claim the rule gave no moment takes the moment of this write**: the
            // claims the rule prepares carry it already, and the numbers it
            // derives (generation.rs) are written without one.
            if let ClaimEvent::RecordCreated { claim, .. } = &mut payload {
                claim.inserted_at.get_or_insert(at);
            }
            payload
        })
        .map(|payload| Event {
            event_kind: String::new(),
            meaning_version: 1,
            actor: Some(actor.clone()),
            run: run.clone(),
            session_card: None,
            request: None,
            part: None,
            occurred_at: Some(at),
            written_at: Some(at),
            imported_source_time: None,
            payload,
        })
        .collect();
    sql::emit(events.clone()).map_err(store)?;
    Ok(Ok(Staged { events, places }))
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
    let record = job::fresh_record();
    let (door, measure) = (Arc::clone(&job.door), Arc::clone(&job.measure));
    let boot_floor: Arc<RequestBoot> = {
        let (boot, fact) = (Arc::clone(&job.boot_floor), fact.clone());
        Arc::new(move |request| boot(&fact, request))
    };
    let boot_floor = Some(boot_floor);
    let run_bots = Some(Arc::clone(&job.run_bots));
    request_of(
        seam,
        Box::new(move |state, declared| {
            // **The request is about the thing under the handle it wears now**, so
            // a caller that typed a former spelling is judged as one that typed the
            // current one.
            let subject = state
                .canonical_handle(&fact.subject.0)
                .unwrap_or_else(|| fact.subject.clone());
            let fact = &NewFact {
                subject,
                ..fact.clone()
            };
            let door = door(state, declared, fact)?;
            // The engine's own records carry keys a verb is refused.
            let route = match door.actor {
                jojobot_domain::actor::Actor::System(_) => Route::Engine,
                _ => Route::Verb,
            };
            Ok(CaptureRequest::of_fact(fact, record, route, door))
        }),
        Box::new(move |state, request| measure(state, fact, request)),
        boot_floor,
        run_bots,
        at,
    )
    .await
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
