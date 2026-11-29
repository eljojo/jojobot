//! **The admission of a capture, decided over the claims State and committed by the
//! caller.** In order: the State is brought level with the log, the verb's builder
//! fills the request from that State, the verb's measure renders the sizes from that
//! same State, and [`prepare`] decides. What it admits comes back as events; the
//! caller appends them as one batch through the [`WritePort`](super::WritePort).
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

use super::job::{self, CaptureJob};
use super::{
    CaptureRequest, ClaimEvent, ClaimsLender, Declined, Measures, Refusal, Route, State, prepare,
};
use crate::log::{Event, RecordId, RunId};
use crate::memory::{MemoryError, NewFact, types::DeclaredType};

/// **The actor of a write that names no bot**: a capture with no job and no writer bot
/// is decided under it, and a run that belongs to a bot then names the bot.
pub const BOTLESS_ACTOR: &str = "jojobot";

/// **Something a decision reads the claims State through.**
pub trait StateView {
    /// Run `read` over the State, or say the State cannot answer.
    fn view<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError>;
}

/// A State held by the caller: the one a group of captures decides over.
impl StateView for State {
    fn view<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        Ok(read(self))
    }
}

/// **The State a lender holds**, read in place.
pub struct Lent<'a>(pub &'a dyn ClaimsLender);

impl StateView for Lent<'_> {
    fn view<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        let mut read = Some(read);
        let mut out = None;
        let answered = self.0.lend(&mut |state| {
            if let Some(read) = read.take() {
                out = Some(read(state));
            }
        });
        match (answered, out) {
            (true, Some(out)) => Ok(out),
            _ => Err(MemoryError::Store(
                "the claims State cannot answer: it is behind the log or not yet filled".into(),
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
pub type Measure<'a> = Box<dyn Fn(&State, &CaptureRequest) -> Measures + Send + 'a>;

/// The boot render of one claim, asked with the request it belongs to.
pub type RequestBoot = dyn Fn(
        &CaptureRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<super::BootFloor>> + Send>>
    + Send
    + Sync;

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
    boot_floor: Option<Arc<RequestBoot>>,
    run_bots: Option<Arc<job::RunBotsMeasure>>,
    at: Timestamp,
) -> Result<CaptureRequest, MemoryError> {
    let mut request = view.view(|state| {
        let declared = state.declared_types();
        let mut request = build(state, &declared)?;
        // **The claim is prepared at this write's moment**, so the rule that
        // decides it hands the State a claim that already has one.
        request.draft.moment = Some(at);
        request.door.measures = measure(state, &request);
        Ok::<_, MemoryError>(request)
    })??;
    // **The boot is rendered only for a write that could make it heavier.** The
    // one writer lets no write land between this render and the decision, so the
    // render sees what the State holds. A boot that cannot be read passes.
    // TEMPORARY(9.3.6) `q-936-answer-path`: the answer path measures the boot from the State at the position the
    // decision reads, as a pure function of it, and this await goes.
    if request.could_grow_the_boot_floor()
        && let Some(boot_floor) = &boot_floor
    {
        request.door.measures.boot_floor = boot_floor(&request).await;
    }
    // **Which bot each run belongs to is asked of a write that could be a thought,
    // and of a write made in a run that names no bot**, for the runs that first
    // wrote the claims on its subject and the run it is written in.
    // TEMPORARY(9.3.6) `q-936-sessions-as-events`: sessions reach the log then.
    let names_no_bot = request.door.run.is_some()
        && !matches!(
            request.door.actor,
            crate::actor::Actor::Bot(_) | crate::actor::Actor::App(_)
        );
    if (request.could_be_a_thought() || names_no_bot)
        && let Some(run_bots) = &run_bots
    {
        let mut runs = view.view(|state| state.first_runs_on(&request.subject))?;
        runs.extend(request.door.run.clone());
        if !runs.is_empty() {
            request.door.runs = run_bots(runs.into_iter().collect()).await?;
        }
    }
    Ok(request)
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
) -> Result<Result<Staged, Declined>, MemoryError> {
    let decided = view.view(|state| {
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
            Err(refusal) => Err((*refusal).declined(state)),
        }
    })?;
    let admitted = match decided {
        Ok(admitted) => admitted,
        Err(refusal) => return Ok(Err(refusal)),
    };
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
    Ok(Ok(Staged { events }))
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
) -> Result<Result<Admission, Declined>, MemoryError> {
    let actor = view.view(|state| actor_of(state, &request))?;
    let staged = match stage(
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
    )? {
        Ok(staged) => staged,
        Err(declined) => return Ok(Err(declined)),
    };
    Ok(Ok(Admission {
        record: request.record.clone(),
        request,
        events: staged.events,
    }))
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
    let (door, measure) = (Arc::clone(&job.door), Arc::clone(&job.measure));
    let boot_floor: Arc<RequestBoot> = {
        let (boot, fact) = (Arc::clone(&job.boot_floor), fact.clone());
        Arc::new(move |request| boot(&fact, request))
    };
    let run_bots = Some(Arc::clone(&job.run_bots));
    request_of(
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
        Box::new(move |state, request| measure(state, fact, request)),
        Some(boot_floor),
        run_bots,
        at,
    )
    .await
}

/// **Decide the capture of `fact` with the job its call carries.**
pub async fn admit_fact(
    view: &impl StateView,
    fact: &NewFact,
    job: &CaptureJob,
    at: Timestamp,
) -> Result<Result<Admission, Declined>, MemoryError> {
    let request = request_of_fact(view, fact, job, at).await?;
    decide(view, request, at)
}

/// **The job a call that carries none is decided under**: the actor named, no bot
/// read for a run, no claim weighed and no boot measured, as the store's writes
/// without a job always were.
pub fn jobless_job(actor: &crate::actor::Actor) -> CaptureJob {
    CaptureJob::new(
        actor,
        None,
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
