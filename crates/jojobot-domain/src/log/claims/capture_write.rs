//! **The admission of a capture, decided over the claims State and committed by the
//! caller.** In order: the State is brought level with the log, the verb's builder
//! fills the request from that State, the verb's measure renders the sizes from that
//! same State, and [`prepare`] decides. What it admits comes back as events; the
//! caller appends them as one batch through the [`FamilyPort`](crate::log::projection::FamilyPort).
//!
//! **Nothing is measured or read before the decision and taken again inside it.** The
//! one writer serialises every write, so the State read here is the State the batch is
//! appended against.
//!
//! The decision reads the State through a [`StateView`], so one body decides over the
//! State the log holds (a single capture) and over that State with the earlier events of
//! the same call already applied (a group of captures).

use std::sync::Arc;

use jiff::Timestamp;

use super::import::live;
use super::job::{self, CaptureJob};
use super::{CaptureRequest, ClaimEvent, Measures, Refusal, Route, State, prepare};
use crate::log::projection::{FamilyImage, FamilyPort, FamilyView};
use crate::log::{Event, RecordId, RunId};
use crate::memory::{MemoryError, NewFact, types::DeclaredType};

/// **The actor of a write that names no bot**: a capture with no job and no writer bot
/// is decided under it, and a run that belongs to a bot then names the bot.
pub const BOTLESS_ACTOR: &str = "jojobot";

/// The families at one applied position, borrowed for a decision.
pub trait StateView {
    fn families<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Result<T, MemoryError>;

    fn view<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        self.families(|view| read(view.claims))
    }
}

impl StateView for FamilyImage {
    fn families<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Result<T, MemoryError> {
        Ok(read(self.view()))
    }
}

/// The writer's families, borrowed in place.
pub struct Lent<'a>(pub &'a dyn FamilyPort);

impl StateView for Lent<'_> {
    fn families<T>(&self, read: impl FnOnce(FamilyView<'_>) -> T) -> Result<T, MemoryError> {
        let mut read = Some(read);
        let mut out = None;
        let answered = self.0.lend(&mut |view| {
            if let Some(read) = read.take() {
                out = Some(read(view));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the writer's families cannot answer: they are behind the log or not yet filled"
                    .into(),
            )),
        }
    }
}

/// Fills the request from the held State: the subject, the draft, and the door
/// (owned keys from the declarations, the app's revocation, the runs and the
/// ageing). Pure: it reads the State it is given and nothing else.
pub type Build<'a> =
    Box<dyn FnOnce(&State, &[DeclaredType]) -> Result<CaptureRequest, MemoryError> + Send + 'a>;

/// Renders the sizes of the request as an answer would carry them. Pure.
pub type Measure<'a> = Box<dyn Fn(FamilyView<'_>, &CaptureRequest) -> Measures + Send + 'a>;

/// What a decision admitted: the request as it was decided and the events to append.
pub struct Admission {
    /// The record the capture created.
    pub record: RecordId,
    pub request: CaptureRequest,
    pub events: Vec<Event<ClaimEvent>>,
}

/// **The request of a capture, filled from the held State**: the subject, the door,
/// the sizes, the boot and the runs, for a write made at `at`.
pub async fn request_of(
    view: &impl StateView,
    build: Build<'_>,
    measure: Measure<'_>,
    reads_runs: bool,
    at: Timestamp,
) -> Result<CaptureRequest, MemoryError> {
    view.families(|view| {
        let state = view.claims;
        let declared = state.declared_types();
        let mut request = build(state, &declared)?;
        // **The claim is prepared at this write's moment**, so the rule that
        // decides it hands the State a claim that already has one.
        request.draft.moment = Some(at);
        request.door.measures = measure(view, &request);
        // **Which bot each run belongs to is read for a write that could be a thought,
        // for one that names a guarded key, and for one made in a run that names no
        // bot**, for the runs that first wrote the claims on its subject and the run
        // it is written in. A guarded key asks who writes the subject, and a writer
        // can be known by its run alone.
        let names_no_bot = request.door.run.is_some()
            && !matches!(
                request.door.actor,
                crate::actor::Actor::Bot(_) | crate::actor::Actor::App(_)
            );
        // A job that reads no run bot never reads the sessions State, so a failed
        // read of it cannot refuse the write.
        let guarded = crate::memory::names_a_guarded_key(&request.fields);
        if reads_runs && (request.could_be_a_thought() || guarded || names_no_bot) {
            let mut runs = state.first_runs_on(&request.subject);
            runs.extend(request.door.run.clone());
            request.door.runs = job::run_bots(&view, runs)?;
        }
        Ok::<_, MemoryError>(request)
    })?
}

/// **What a decision staged**: the events to append.
pub struct Staged {
    pub events: Vec<Event<ClaimEvent>>,
}

/// **Decide over the held State.** `decide` is the rule: it answers the events and the
/// day a claim the batch must write is dated. A refusal stages nothing and is answered
/// from the State that refused, before it can move.
pub fn stage(
    view: &impl StateView,
    actor: &crate::actor::Actor,
    run: Option<RunId>,
    at: Timestamp,
    decide: impl FnOnce(
        &State,
        &[DeclaredType],
    ) -> Result<(Vec<ClaimEvent>, jiff::civil::Date), Box<Refusal>>,
) -> Result<Staged, MemoryError> {
    let admitted = view.view(|state| {
        let declared = state.declared_types();
        match decide(state, &declared) {
            // **A write that changes the spec of a bot request carries its number
            // when it is admitted**, so the log holds the number too. The seam
            // leaves a batch alone that holds its own.
            Ok((mut admitted, recorded_at)) => {
                let numbers =
                    state.generation_events(&admitted, &declared, recorded_at, job::fresh_record);
                admitted.extend(numbers);
                Ok(admitted)
            }
            Err(refusal) => Err((*refusal).error(state)),
        }
    })??;
    let events = admitted
        .into_iter()
        .map(|mut payload| {
            // **A claim the rule gave no moment takes the moment of this write**: the
            // claims the rule prepares carry it already, and the numbers it derives
            // (generation.rs) are written without one.
            if let ClaimEvent::RecordCreated { claim, .. } = &mut payload {
                claim.inserted_at.get_or_insert(at);
            }
            payload
        })
        .map(|payload| Event {
            actor: Some(actor.clone()),
            run: run.clone(),
            occurred_at: Some(at),
            ..live(payload, at, None)
        })
        .collect();
    Ok(Staged { events })
}

/// **The actor a decision files a write under.**
///
/// **A bot's write is filed under the id the bot is filed under**, which a rename
/// never changes (rule 268), and never under the handle it wore. **A write that
/// names no bot is the bot's of its run**, when the run belongs to one: a reader
/// that holds no sessions then tells whose claim it was.
fn actor_of(state: &State, request: &CaptureRequest) -> crate::actor::Actor {
    use crate::actor::Actor;
    // A bot is named by the id it is filed under or by a handle.
    let filed = |bot: &crate::memory::EntityId| {
        let id = crate::log::ObjectId(bot.0.clone());
        let object = match state.object(&id) {
            Some(_) => Some(state.survivor(&id).clone()),
            None => state.resolve(bot.as_str()).cloned(),
        };
        object.map(|object| Actor::Bot(crate::memory::EntityId(object.0)))
    };
    match &request.door.actor {
        // **A creation made in a run keeps its writer on the run alone.** The job's bot
        // is the licence's caller, and filing it too would put the writer in two places.
        Actor::Bot(_) if request.door.creating && request.door.run.is_some() => {
            Actor::System(BOTLESS_ACTOR.into())
        }
        Actor::Bot(bot) => filed(bot).unwrap_or_else(|| request.door.actor.clone()),
        Actor::App(_) => request.door.actor.clone(),
        // **Only the actor of a verb that names no bot takes the bot of its run.**
        // An engine record written inside a bot's run (a first claim, a companion
        // claim) stays the engine's own: filing it under the bot would make that bot
        // its first writer for good.
        Actor::System(who) if who == BOTLESS_ACTOR => request
            .door
            .run
            .as_ref()
            .and_then(|run| request.door.runs.get(run))
            .and_then(filed)
            .unwrap_or_else(|| request.door.actor.clone()),
        other => other.clone(),
    }
}

/// **Decide a request filled by [`request_of`]** and stage what it admits.
pub fn decide(
    view: &impl StateView,
    request: CaptureRequest,
    at: Timestamp,
) -> Result<Admission, MemoryError> {
    let actor = view.view(|state| actor_of(state, &request))?;
    let staged = stage(
        view,
        &actor,
        request.door.run.clone(),
        at,
        |state, declared| {
            Ok((
                prepare(state, declared, &request)?,
                request.draft.recorded_at,
            ))
        },
    )?;
    Ok(Admission {
        record: request.record.clone(),
        request,
        events: staged.events,
    })
}

/// **The request to capture `fact` with the job its call carries**: the door is
/// filled from the held State, the sizes are rendered from it, and the claim is
/// written under a fresh record.
pub async fn request_of_fact(
    view: &impl StateView,
    fact: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<CaptureRequest, MemoryError> {
    let record = job::fresh_record();
    let reads_run_bots = job.reads_run_bots;
    let (door, measure) = (Arc::clone(&job.door), Arc::clone(&job.measure));
    let request = request_of(
        view,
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
                crate::actor::Actor::System(_) => Route::Engine,
                _ => Route::Verb,
            };
            Ok(CaptureRequest::of_fact(fact, record, route, door))
        }),
        Box::new(move |view, request| measure(view, fact, request)),
        reads_run_bots,
        at,
    )
    .await?;
    Ok(request)
}

/// **Decide the capture of `fact` with the job its call carries.**
pub async fn admit_fact(
    view: &impl StateView,
    fact: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Admission, MemoryError> {
    let request = request_of_fact(view, fact, job, at).await?;
    decide(view, request, at)
}

/// **The job a call that carries none is decided under**: the actor named, no claim
/// weighed and no boot measured, as the store's writes without a job always were.
pub fn jobless_job(actor: &crate::actor::Actor) -> CaptureJob {
    CaptureJob::new(
        actor,
        Arc::new(|_, _| {
            Some(super::ClaimSize {
                size: 0,
                room: usize::MAX,
                row: None,
            })
        }),
        None,
    )
}

/// **The actor of a claim written with no job**: the app that stamped it, else the
/// bot the claim names as its writer, else the engine.
pub fn jobless_actor(fact: &NewFact) -> crate::actor::Actor {
    use crate::actor::Actor;
    let app = fact
        .app_stamp
        .as_ref()
        .and_then(|stamp| crate::app::AppId::parse(&stamp.app).ok());
    match (&fact.written_by_bot, app) {
        (_, Some(app)) => Actor::App(app),
        (Some(bot), None) => Actor::Bot(bot.clone()),
        (None, None) => Actor::System(BOTLESS_ACTOR.into()),
    }
}
