//! **The memory writes, through one handle.**
//!
//! A [`Writes`] is the twin of [`Reads`](super::Reads): a concrete, cheaply cloned handle
//! on the claims' door to the log. Each verb settles the State, decides over it, and
//! commits its events with the id of the call as one append.
//!
//! **A verb has one body.** [`Writes::run`] enters it through the writer's queue and tells
//! the layers that follow the log how it ended. A refusal leaves a body by `?` as a
//! [`MemoryError`]; a block is an answer, so [`Writes::guarded`] makes it one.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use jiff::civil::Date;

use super::after_append::touched_by;
use super::capture_write::{
    Admission, Lent, StateView, admit_fact, decide, jobless_actor, jobless_job, request_of_fact,
};
use super::entity_write::{
    ArchiveRequest, ProseRequest, entity_named, is_supplied_handle, prepare_add_entity,
    prepare_archive, prepare_overlay_edit, prepare_restore, prepare_set_prose,
    prepare_update_entity,
};
use super::import::live;
use super::lease_home::{LeaseHome, after_append, check_claim, renew_in_place, renewal_moment};
use super::patch_write;
use super::type_change::{self, FoldOverride, TypeDeclaration};
use super::{
    ClaimEvent, MergeRequest, RenameInputs, RenameRequest, State, job, prepare_merge,
    prepare_rename,
};
use crate::clock::Clock;
use crate::log::command::Log;
use crate::log::projection::{FamilyPort, Member};
use crate::log::watch::{End, Landed, Operation, Rail, Watched};
use crate::log::{Event, ObjectId};
use crate::memory::mention;
use crate::memory::{
    self as memory, Archived, Entity, EntityId, EntityPatch, Fact, FactAddress, FactPatch, Guarded,
    MemoryError, Merge, NewEntity, NewFact, Retraction, types,
};
use crate::request::{Reservation, json_text};

/// **A cheap handle on the memory writes.** Cloning it shares the one write path.
#[derive(Clone)]
pub struct Writes {
    log: Log,
    clock: Clock,
    /// **A clock a case moves between two writes.** When it is held, each write reads the
    /// clock from it, and the fixed `clock` is the one the handle was made with.
    hand: Option<Arc<std::sync::Mutex<Clock>>>,
    /// HEARTBEAT (rule 743): where a role's renewals are kept, which a write that
    /// moves a lease tells after its batch has landed.
    lease_home: Option<Arc<dyn LeaseHome>>,
    /// Where a key for a new thing comes from. A value, so a case can supply a draw
    /// that collides and watch the retry.
    draw: Arc<dyn Fn() -> String + Send + Sync>,
    /// **Work a case runs before each verb enters the writer's queue.** Compiled with the
    /// `testing` feature alone, so a served build has neither the field nor the check.
    #[cfg(feature = "testing")]
    before: Option<BeforeWrite>,
}

/// Bookkeeping admitted beside a primary claim, before the one append.
#[derive(Debug, Clone, Default)]
pub struct Companions {
    pub schedule: Option<NewFact>,
    pub clear_due: Option<ClearDue>,
    pub review_mark: Option<ReviewMark>,
    pub chunks: Vec<ChunkPatch>,
}

/// One continuation-order or neighboring-head edge edit, in the move's order.
#[derive(Debug, Clone)]
pub struct ChunkPatch {
    pub address: FactAddress,
    pub patch: FactPatch,
    pub caller: EntityId,
}

#[derive(Debug, Clone)]
pub struct ClearDue {
    pub subject: EntityId,
    pub caller: EntityId,
    pub session: Option<String>,
}

/// The caller chooses the first mark or the addressed standing mark's rewrite.
#[derive(Debug, Clone)]
pub enum ReviewMark {
    First(NewFact),
    Patch {
        address: FactAddress,
        patch: FactPatch,
        caller: EntityId,
    },
}

#[derive(Debug, Clone)]
pub enum CompanionOutcome {
    Written(Box<Fact>),
    NoOp,
}

#[derive(Debug, Clone, Default)]
pub struct CompanionOutcomes {
    pub schedule: Option<CompanionOutcome>,
    pub clear_due: Option<CompanionOutcome>,
    pub review_mark: Option<CompanionOutcome>,
    pub chunks: Vec<CompanionOutcome>,
}

#[derive(Debug, Clone)]
pub struct WithCompanions<T> {
    pub primary: T,
    pub companions: CompanionOutcomes,
}

impl CompanionOutcomes {
    /// The lost-answer receipt keeps the same outcomes as the immediate answer.
    fn landed(&self, mut primary: String) -> String {
        let mut outcomes = Vec::new();
        for (name, outcome) in [
            ("schedule", &self.schedule),
            ("clear_due", &self.clear_due),
            ("review_mark", &self.review_mark),
        ] {
            let Some(outcome) = outcome else { continue };
            outcomes.push(format!("{}:{}", json_text(name), outcome.landed()));
        }
        if !self.chunks.is_empty() {
            let chunks: Vec<_> = self.chunks.iter().map(CompanionOutcome::landed).collect();
            outcomes.push(format!("\"chunks\":[{}]", chunks.join(",")));
        }
        if !outcomes.is_empty() {
            primary.pop();
            primary.push_str(&format!(",\"companions\":{{{}}}}}", outcomes.join(",")));
        }
        primary
    }

    fn render(&mut self, state: &State) -> Result<(), MemoryError> {
        for outcome in [
            &mut self.schedule,
            &mut self.clear_due,
            &mut self.review_mark,
        ]
        .into_iter()
        .flatten()
        .chain(&mut self.chunks)
        {
            if let CompanionOutcome::Written(fact) = outcome {
                mention::rendered_fact_after(state, fact)?;
            }
        }
        Ok(())
    }
}

impl CompanionOutcome {
    fn landed(&self) -> String {
        match self {
            Self::Written(fact) => format!(
                "{{\"status\":\"written\",\"address\":{}}}",
                json_text(&fact.address().to_string())
            ),
            Self::NoOp => "{\"status\":\"no-op\"}".to_string(),
        }
    }
}

/// What a case runs once a verb has done its reads and has not yet entered the queue.
#[cfg(feature = "testing")]
type BeforeWrite =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

/// **What enters the writer's queue with an owned piece of work**: it runs the work in
/// the one writer, which serialises every write, and answers when the work is done.
/// The store's writer builds it; a case builds one over a queue of its own.
pub type Serial = Arc<
    dyn Fn(
            std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// How many passes a race for one app attempt may take before the write gives up.
const APP_ATTEMPTS: usize = 3;

/// The length of a key drawn for a new thing.
const KEY_LEN: usize = 6;
/// How many draws a new key may take before the write gives up.
const KEY_ATTEMPTS: usize = 64;

/// What a verb answers: a block is an answer, and any other refusal is an error.
fn answered<T>(decided: Result<T, MemoryError>) -> Result<Guarded<T>, MemoryError> {
    match decided {
        Ok(written) => Ok(Guarded::Written(written)),
        Err(MemoryError::Blocked {
            attempted,
            candidates,
        }) => Ok(Guarded::Blocked {
            attempted,
            candidates,
        }),
        Err(error) => Err(error),
    }
}

/// [`answered`] the other way, so a body leaves by `?` at a step that blocks.
fn unblocked<T>(guarded: Guarded<T>) -> Result<T, MemoryError> {
    match guarded {
        Guarded::Written(written) => Ok(written),
        Guarded::Blocked {
            attempted,
            candidates,
        } => Err(MemoryError::Blocked {
            attempted,
            candidates,
        }),
    }
}

/// What a step that no name may block is refused with, when a name blocks it.
fn if_blocked(error: MemoryError, refused: impl FnOnce(EntityId) -> MemoryError) -> MemoryError {
    match error {
        MemoryError::Blocked { attempted, .. } => refused(attempted),
        error => error,
    }
}

/// How a call that answered `error` ended, as [`End`] tells it of the log's own errors.
fn end_of(error: &MemoryError) -> End {
    match error {
        MemoryError::Store(_) | MemoryError::Indeterminate | MemoryError::Conflict => {
            End::StoreError
        }
        _ => End::Refused,
    }
}

/// A State that does not hold what a landed or staged batch wrote to it.
fn not_held(what: &str) -> MemoryError {
    MemoryError::Store(format!("{what} is not held"))
}

/// **The id of the call, spent with `landed`**, which is what a repeat of the call is
/// answered. It is taken once the write is decided: a refusal or a block before that leaves
/// the id unspent.
fn receipt(landed: String) -> Option<(Reservation, String)> {
    crate::request::take().map(|reservation| (reservation, landed))
}

/// What a repeat of a call that wrote one thing is answered: the handle it wrote.
fn handle_landed(handle: &EntityId) -> String {
    format!("{{\"handle\":{}}}", json_text(handle.as_str()))
}

/// What a repeat of a call that made a thing and a claim about it is answered.
fn made_landed(handle: &EntityId, fact: &Fact) -> String {
    format!(
        "{{\"handle\":{},\"address\":{}}}",
        json_text(handle.as_str()),
        json_text(&fact.address().to_string()),
    )
}

/// The events a decision admitted, as this call writes them.
fn stamped(
    events: Vec<ClaimEvent>,
    at: jiff::Timestamp,
    session: Option<&str>,
) -> Vec<Event<ClaimEvent>> {
    events
        .into_iter()
        .map(|payload| live(payload, at, session.map(str::to_string)))
        .collect()
}

/// The handle the object an admitted decision revised wears now.
fn handle_of_revision(state: &State, events: &[ClaimEvent]) -> Result<EntityId, MemoryError> {
    events
        .iter()
        .find_map(|event| match event {
            ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
            _ => None,
        })
        .ok_or_else(|| MemoryError::Store("no handle".to_string()))
}

/// **A write of more than one decision.** Each claim is decided over a copy of the State
/// with the events decided before it applied, so it finds what the write made or changed;
/// the batch commits as one append or not at all.
struct Batch {
    working: crate::log::projection::FamilyImage,
    events: Vec<Event<ClaimEvent>>,
    at: jiff::Timestamp,
}

impl Batch {
    /// Stage `events`: apply them to the copy and keep them for the append.
    fn stage(&mut self, events: Vec<Event<ClaimEvent>>) {
        for event in &events {
            let _ = self.working.claims.apply(event);
        }
        self.events.extend(events);
    }

    /// **Decide `claim` over the copy**, and stage its events. The record it made is
    /// answered; a block or a refusal stages nothing.
    async fn admit(
        &mut self,
        claim: &NewFact,
        job: &job::CaptureJob,
    ) -> Result<super::RecordId, MemoryError> {
        let admitted = admit_fact(&self.working, claim, job, self.at).await?;
        self.stage(admitted.events);
        Ok(admitted.record)
    }

    /// **Decide the first claim of a thing this batch creates**, as [`Self::admit`]
    /// does, with the licence judging it as a creation.
    async fn admit_first(
        &mut self,
        claim: &NewFact,
        job: &job::CaptureJob,
    ) -> Result<super::RecordId, MemoryError> {
        let mut request = request_of_fact(&self.working, claim, job, self.at).await?;
        request.door.creating = true;
        let admitted = decide(&self.working, request, self.at)?;
        self.stage(admitted.events);
        Ok(admitted.record)
    }

    /// The claim a record made, as the batch holds it.
    fn fact(&self, record: &super::RecordId) -> Result<Fact, MemoryError> {
        let fact = self.working.claims.fact(record);
        fact.ok_or_else(|| not_held("an admitted claim"))
    }
}

/// The steps of a write, which each verb takes in this order.
impl Writes {
    /// **Run one verb in the writer's queue**, and tell the watchers how long the caller
    /// waited and how the call ended. The work is boxed here, so the caller's future holds a
    /// pointer to it.
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, MemoryError>> + Send + 'static,
    ) -> impl Future<Output = Result<T, MemoryError>> + Send {
        let work = Box::pin(work);
        async move {
            self.log.has_its_writer()?;
            #[cfg(feature = "testing")]
            if let Some(before) = &self.before {
                before().await;
            }
            let began = std::time::Instant::now();
            let answer = self.log.serially(work).await;
            let end = answer.as_ref().map_or_else(end_of, |_| End::Ok);
            self.log
                .watched
                .ended(Some(Rail::Memory), Operation::Write, end, began);
            answer
        }
    }

    /// [`Self::run`], for a verb that a name the guard does not know can block.
    fn guarded<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, MemoryError>> + Send + 'static,
    ) -> impl Future<Output = Result<Guarded<T>, MemoryError>> + Send {
        let work = Box::pin(work);
        self.run(async move { answered(work.await) })
    }

    /// The clock this write stamps with: the hand's, when a case holds one.
    fn clock(&self) -> Clock {
        match &self.hand {
            Some(hand) => *hand.lock().expect("the hand of the clock is not poisoned"),
            None => self.clock,
        }
    }

    /// The State the log holds, for a decision that reads it more than once.
    fn lent(&self) -> Lent<'_> {
        Lent(self.log.port.as_ref())
    }

    /// Run `read` over the State the log holds, or say the State cannot answer.
    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        self.lent().view(read)
    }

    /// **Which bot each run behind a write on `home` belongs to**: the runs that
    /// first wrote its claims and the run the write is made in, read at one position.
    fn run_bots(
        &self,
        home: &str,
        session: Option<&str>,
    ) -> Result<BTreeMap<crate::log::RunId, EntityId>, MemoryError> {
        self.lent().families(|view| {
            let mut runs = view.claims.first_runs_on(home);
            runs.extend(session.map(|run| crate::log::RunId(run.into())));
            job::run_bots(&view, runs)
        })?
    }

    /// **The kinds the State holds**, and no others. A State no reconcile has filled with
    /// kinds declares none, and an empty set refuses every write as an unseeded store:
    /// the kinds this process has seen declared are not a stand-in for them.
    fn kinds(&self) -> Result<memory::kinds::KindSet, MemoryError> {
        Ok(memory::kinds::KindSet::new(
            self.read(|state| state.declared_kinds())?,
        ))
    }

    /// **Bring the State level with the log**, which each verb does before it reads.
    async fn settled(&self) -> Result<(), MemoryError> {
        Ok(self.log.port.settle().await?)
    }

    /// **A key no object holds**, drawn until the State says it is free.
    fn free_key(&self) -> Result<ObjectId, MemoryError> {
        for _ in 0..KEY_ATTEMPTS {
            let key = ObjectId((self.draw)());
            if !self.read(|state| state.holds_object(&key))? {
                return Ok(key);
            }
        }
        Err(MemoryError::Store(
            "no free entity key could be drawn".into(),
        ))
    }

    /// **Begin a batch with the events a decision admitted**, applied to a copy of the State.
    fn begin(
        &self,
        events: Vec<ClaimEvent>,
        at: jiff::Timestamp,
        session: Option<&str>,
    ) -> Result<Batch, MemoryError> {
        let mut batch = Batch {
            working: self.lent().families(|view| view.to_owned())?,
            events: Vec::new(),
            at,
        };
        batch.stage(stamped(events, at, session));
        Ok(batch)
    }

    /// Admit each companion against the events staged before it. Nothing reaches
    /// the log until every companion has been admitted.
    async fn accompany(
        &self,
        batch: &mut Batch,
        primary: &Fact,
        companions: Companions,
    ) -> Result<CompanionOutcomes, MemoryError> {
        let mut outcomes = CompanionOutcomes::default();
        for chunk in companions.chunks {
            let fact = self
                .companion_patch(batch, &chunk.address, chunk.patch, &chunk.caller)
                .await?;
            outcomes
                .chunks
                .push(CompanionOutcome::Written(Box::new(fact)));
        }
        if let Some(mut schedule) = companions.schedule {
            schedule.derived_from = Some(primary.address());
            outcomes.schedule = Some(self.companion_capture(batch, schedule).await?);
        }
        if let Some(clear) = companions.clear_due {
            let state = &batch.working.claims;
            let facts = super::Reads::recall_from(state, &clear.subject)?;
            let object = state
                .resolved_object(&clear.subject)
                .ok_or_else(|| state.unknown_entity(&clear.subject))?;
            let backing = state.backing(object, &state.declared_types());
            let carrier = backing.get(crate::attention::DUE_ON).and_then(|held| {
                facts.into_iter().find(|fact| {
                    fact.status == memory::FactStatus::Active
                        && fact.id == held.fact
                        && fact.fields.contains_key(crate::attention::DUE_ON)
                })
            });
            outcomes.clear_due = Some(match carrier {
                None => CompanionOutcome::NoOp,
                Some(carrier) => {
                    let patch = FactPatch {
                        clear_fields: vec![crate::attention::DUE_ON.to_string()],
                        session: clear.session,
                        ..Default::default()
                    };
                    let fact = self
                        .companion_patch(batch, &carrier.address(), patch, &clear.caller)
                        .await?;
                    CompanionOutcome::Written(Box::new(fact))
                }
            });
        }
        if let Some(mark) = companions.review_mark {
            outcomes.review_mark = Some(match mark {
                ReviewMark::First(fact) => self.companion_capture(batch, fact).await?,
                ReviewMark::Patch {
                    address,
                    patch,
                    caller,
                } => {
                    let fact = self
                        .companion_patch(batch, &address, patch, &caller)
                        .await?;
                    CompanionOutcome::Written(Box::new(fact))
                }
            });
        }
        Ok(outcomes)
    }

    async fn companion_capture(
        &self,
        batch: &mut Batch,
        fact: NewFact,
    ) -> Result<CompanionOutcome, MemoryError> {
        memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        let admitted = self
            .decide_capture(&batch.working, &self.kinds()?, fact, batch.at)
            .await?;
        batch.stage(admitted.events);
        Ok(CompanionOutcome::Written(Box::new(
            batch.fact(&admitted.record)?,
        )))
    }

    async fn companion_patch(
        &self,
        batch: &mut Batch,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Fact, MemoryError> {
        memory::owned::refuse_overlay_keys_in_patch(&patch)?;
        let (admitted, _) = self
            .admit_edit(&batch.working, address, patch, caller, batch.at)
            .await?;
        batch.stage(admitted.staged.events);
        batch.fact(&admitted.edited)
    }

    /// Standalone and companion edits prepare and judge the same request. A typed
    /// role move owns its lease check; an ordinary edit of a role checks the home.
    async fn admit_edit(
        &self,
        view: &(impl StateView + Sync),
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        at: jiff::Timestamp,
    ) -> Result<(patch_write::Patched, Option<String>), MemoryError> {
        let (patch, _) =
            unblocked(view.view(|state| mention::prepare_edit(state, address, patch))??)?;
        let renewal = renewal_moment(&patch);
        let runs = view.families(|view| {
            let mut runs = view.claims.first_runs_on(address.home.as_str());
            runs.extend(
                patch
                    .session
                    .as_ref()
                    .map(|run| crate::log::RunId(run.clone())),
            );
            job::run_bots(&view, runs)
        })??;
        let heartbeat_fields = (patch.role_move.is_none()
            && memory::role_named_by(&address.home).is_some())
        .then(|| patch.fields.clone());
        let request = patch_write::request_of(address, patch, caller, runs);
        let admitted = patch_write::admit_patch(view, request, at)?;
        if let (Some(home), Some(fields)) = (&self.lease_home, &heartbeat_fields) {
            check_claim(home.as_ref(), view, &address.home, fields).await?;
        }
        Ok((admitted, renewal))
    }

    /// **Append the claims events of one write**, with the id it spends.
    async fn append(
        &self,
        receipt: Option<(Reservation, String)>,
        events: &[Event<ClaimEvent>],
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        let members = events.iter().cloned().map(Member::Claims).collect();
        Ok(self.log.port.submit(receipt, members, at).await?)
    }

    /// **Commit one write and tell who follows it, in the one order**: the append, the
    /// heartbeat home, then the layers that follow the log, so a layer reads the home as the
    /// caller will. The call has landed at the append, so neither later step fails it.
    async fn commit(
        &self,
        events: &[Event<ClaimEvent>],
        at: jiff::Timestamp,
        landed: String,
        renewal: Option<&str>,
    ) -> Result<(), MemoryError> {
        self.check_boot(events, at)?;
        self.append(receipt(landed), events, at).await?;
        self.kept(events, renewal).await;
        self.landed(events).await;
        Ok(())
    }

    fn check_boot(
        &self,
        events: &[Event<ClaimEvent>],
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        if let Some(measure) = job::current().and_then(|job| job.boot)
            && let Some(refused) = self.lent().families(|view| {
                super::prepare::limits::refuses_boot(view, events, at, &*measure)
            })?
        {
            return Err(refused);
        }
        Ok(())
    }

    /// **Tell the heartbeat home what a landed batch did to the leases it moved.** A home
    /// that cannot be written does not fail the call.
    async fn kept(&self, events: &[Event<ClaimEvent>], renewal: Option<&str>) {
        if let Some(home) = &self.lease_home {
            after_append(home.as_ref(), &self.lent(), events, renewal).await;
        }
    }

    /// **Tell the watchers which things a landed write touched.**
    async fn landed(&self, events: &[Event<ClaimEvent>]) {
        if let Ok(landed) = self.read(|state| touched_by(state, events)) {
            self.log.watched.landed(&landed).await;
        }
    }

    /// **Decide one capture over `view`.** Its words are resolved and the ordered admission
    /// judges it, which owns the source and reference refusals. A newer heartbeat can still
    /// refuse the claim of a role before anything commits. A call that carries no job is
    /// decided under the job of its claim.
    async fn decide_capture(
        &self,
        view: &(impl StateView + Sync),
        kinds: &memory::kinds::KindSet,
        fact: NewFact,
        at: jiff::Timestamp,
    ) -> Result<Admission, MemoryError> {
        memory::validate_new_fact_in(kinds, &fact)?;
        let (fact, _) = unblocked(view.view(|state| mention::prepare_fact(state, fact))??)?;
        let job = job::current().unwrap_or_else(|| jobless_job(&jobless_actor(&fact)));
        let admitted = Box::pin(admit_fact(view, &fact, &job, at)).await?;
        if let Some(home) = &self.lease_home {
            check_claim(home.as_ref(), view, &fact.subject, &fact.fields).await?;
        }
        Ok(admitted)
    }

    /// **A claim captured as one append.** The keys that carry the operator's name are
    /// refused to a caller before this; the edit of a supplied record writes them.
    async fn captured(
        &self,
        fact: NewFact,
        companions: Companions,
    ) -> Result<WithCompanions<Fact>, MemoryError> {
        self.settled().await?;
        let at = self.clock().now();
        let kinds = self.kinds()?;
        let admitted = self.decide_capture(&self.lent(), &kinds, fact, at).await?;
        let mut batch = self.begin(Vec::new(), at, None)?;
        batch.stage(admitted.events);
        let mut stored = batch.fact(&admitted.record)?;
        let mut companions = self.accompany(&mut batch, &stored, companions).await?;
        let landed = format!(
            "{{\"address\":{}}}",
            json_text(&stored.address().to_string())
        );
        self.commit(&batch.events, at, companions.landed(landed), None)
            .await?;
        stored = batch.fact(&admitted.record)?;
        self.read(|state| mention::rendered_fact_after(state, &mut stored))??;
        self.read(|state| companions.render(state))??;
        Ok(WithCompanions {
            primary: stored,
            companions,
        })
    }

    /// **An edit of a record the build supplies.** `None` when the handle is no supplied
    /// record, and the caller edits it as any stored thing. The operator's name and aliases
    /// are one claim's settings on the record (rule 508): the claim is the edit's own, with
    /// the settings laid on it when the call carries one. An edit that names no label is that
    /// claim alone, and the record is answered as the State lists it.
    async fn overlay_write(
        &self,
        handle: &EntityId,
        patch: &EntityPatch,
        claim: Option<NewFact>,
        companions: Companions,
    ) -> Result<Option<(Entity, Option<Fact>, CompanionOutcomes)>, MemoryError> {
        if !patch.edits_a_label()
            && let Some(claim) = claim.clone()
            && self.read(|state| is_supplied_handle(state, handle.as_str()))?
        {
            let entity = self.read(|state| entity_named(state, handle.as_str()))??;
            let written = self.captured(claim, companions).await?;
            return Ok(Some((entity, Some(written.primary), written.companions)));
        }
        let decided = self.read(|state| prepare_overlay_edit(state, handle.as_str(), patch))??;
        let Some(edit) = decided else {
            return Ok(None);
        };
        let carried = claim.is_some();
        let mut claim = claim.unwrap_or_else(|| {
            let mut fact = NewFact::about(
                handle.clone(),
                format!("Set the {} of this record.", edit.what),
                self.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            fact.session = patch.session.clone();
            fact
        });
        claim.sets.extend(edit.fields.keys().cloned());
        claim.fields.extend(edit.fields);
        let written = self.captured(claim, companions).await?;
        Ok(Some((
            edit.after,
            carried.then_some(written.primary),
            written.companions,
        )))
    }
}

/// How the handle is built.
impl Writes {
    /// **The handle over the log**: each verb decides over its State and commits through it.
    pub fn over_log(port: Arc<dyn FamilyPort>, clock: Clock) -> Writes {
        Writes {
            log: Log::new(port, "claims"),
            clock,
            hand: None,
            lease_home: None,
            draw: Arc::new(|| crate::handle::draw(KEY_LEN)),
            #[cfg(feature = "testing")]
            before: None,
        }
    }

    /// **Stamp with a clock a case moves.** The handle reads the clock from `hand` at each
    /// write, so a case that moves the hand between two writes has them stamped on two days.
    pub fn on_a_clock_that_moves(mut self, hand: Arc<std::sync::Mutex<Clock>>) -> Writes {
        self.hand = Some(hand);
        self
    }

    /// **Tell the handle where a role's renewals are kept** (HEARTBEAT, rule 743). A
    /// handle with none writes a role's claim to the log and keeps no home.
    pub fn with_lease_home(mut self, home: Arc<dyn LeaseHome>) -> Writes {
        self.lease_home = Some(home);
        self
    }

    /// **Tell `watched` too of each write**: how it ended, and which things it touched when it
    /// landed.
    pub fn watched_by(mut self, watched: Watched) -> Writes {
        self.log = self.log.watched_by(watched);
        self
    }

    /// This handle with another source of keys for new things.
    pub fn drawing(mut self, draw: Arc<dyn Fn() -> String + Send + Sync>) -> Writes {
        self.draw = draw;
        self
    }

    /// **Run `before` ahead of every verb of this handle**, after the verb has made its reads
    /// and before it enters the writer's queue. A second session's write made there, through
    /// a handle that has no hook, lands between the verb's read and the write that carries its
    /// edit. The hook is outside the queue, so a write made in it cannot wait on the verb.
    #[cfg(feature = "testing")]
    pub fn with_before_write<F, Fut>(mut self, before: F) -> Writes
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.before = Some(Arc::new(move || Box::pin(before())));
        self
    }

    /// **Run every verb in `serial`**, the writer's queue, with an owned copy of its call. A
    /// handle with none runs a verb in the task that called it.
    pub fn serialised_by(mut self, serial: Serial) -> Writes {
        self.log = self.log.serialised_by(serial);
        self
    }
}

/// The verbs on things.
impl Writes {
    /// **A creation.** The key is drawn free in the State.
    pub async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        let me = self.clone();
        self.guarded(async move {
            me.settled().await?;
            let key = me.free_key()?;
            let (events, entity) = me.read(|state| prepare_add_entity(state, &new, &key))??;
            let at = me.clock().now();
            let events = stamped(events, at, new.session.as_deref());
            me.commit(&events, at, handle_landed(&entity.id), None)
                .await?;
            Ok(entity)
        })
        .await
    }

    /// **A creation and its first claim as one append.** A block of either creates nothing.
    /// The engine's own records written beside the claim are decided under the engine's job,
    /// after it.
    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        mut first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let me = self.clone();
        self.guarded(async move {
            memory::owned::refuse_overlay_keys(first.fields.keys())?;
            let about = |what: &str, claim: &NewFact| match claim.subject == new.id {
                true => Ok(()),
                false => Err(MemoryError::InvalidFact(format!(
                    "{what} is about {}, and the thing being made is {}",
                    claim.subject, new.id
                ))),
            };
            about("the first claim", &first)?;
            let also = std::mem::take(&mut first.also_written);
            me.settled().await?;
            let kinds = me.kinds()?;
            for record in &also {
                about("a record written with the first claim", record)?;
                memory::validate_new_fact_in(&kinds, record)?;
            }
            memory::validate_new_fact_in(&kinds, &first)?;
            let (first, _) = unblocked(me.read(|state| mention::prepare_fact(state, first))??)?;
            let key = me.free_key()?;
            let (events, entity) = me.read(|state| prepare_add_entity(state, &new, &key))??;
            let at = me.clock().now();
            let mut batch = me.begin(events, at, new.session.as_deref())?;
            let job = job::current().unwrap_or_else(|| jobless_job(&jobless_actor(&first)));
            let record = Box::pin(batch.admit_first(&first, &job)).await?;
            // **No run is read for a companion**, so its `door.runs` is empty and
            // the thought and room judgments (`written_by_another`, `is_a_thought`)
            // see no other bot. The one production companion draws no edge, so
            // none of them reads it today.
            let engine = jobless_job(&crate::actor::Actor::System("first_claim".into()))
                .reading_no_run_bot();
            for record in &also {
                Box::pin(batch.admit(record, &engine)).await?;
            }
            let mut fact = batch.fact(&record)?;
            let landed = made_landed(&entity.id, &fact);
            me.commit(&batch.events, at, landed, None).await?;
            me.read(|state| mention::rendered_fact_after(state, &mut fact))??;
            Ok((entity, fact))
        })
        .await
    }

    /// **An edit of a thing.** A record the build supplies is edited as one claim's settings
    /// (rule 508), which is a claim write.
    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let (me, handle) = (self.clone(), handle.clone());
        self.guarded(async move {
            me.settled().await?;
            memory::validate_write_subject_in(&me.kinds()?, &handle)?;
            if let Some((entity, _, _)) =
                Box::pin(me.overlay_write(&handle, &patch, None, Companions::default())).await?
            {
                return Ok(entity);
            }
            let at = me.clock().now();
            let (events, entity) = me.read(|state| {
                prepare_update_entity(state, handle.as_str(), &patch, &job::current_actor())
            })??;
            let events = stamped(events, at, patch.session.as_deref());
            me.commit(&events, at, handle_landed(&entity.id), None)
                .await?;
            Ok(entity)
        })
        .await
    }

    /// **An edit of a thing and a claim about it as one append.** The claim is decided over
    /// the State the edit staged; a block of either writes neither. An edit of a record the
    /// build supplies is a claim write of its own, decided on the overlay.
    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        self.update_entity_with_claim_and_companions(handle, patch, claim, Companions::default())
            .await
            .and_then(|answer| answered(unblocked(answer).map(|written| written.primary)))
    }

    /// The entity edit and its primary claim with their bookkeeping in one append.
    pub async fn update_entity_with_claim_and_companions(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
        companions: Companions,
    ) -> Result<Guarded<WithCompanions<(Entity, Fact)>>, MemoryError> {
        let (me, handle) = (self.clone(), handle.clone());
        self.guarded(async move {
            memory::owned::refuse_overlay_keys(claim.fields.keys())?;
            me.settled().await?;
            let kinds = me.kinds()?;
            memory::validate_write_subject_in(&kinds, &handle)?;
            if claim.subject != handle {
                return Err(MemoryError::InvalidFact(format!(
                    "the claim is about {}, and the thing being edited is {handle}",
                    claim.subject
                )));
            }
            memory::validate_new_fact_in(&kinds, &claim)?;
            let overlay =
                me.overlay_write(&handle, &patch, Some(claim.clone()), companions.clone());
            if let Some((entity, fact, companions)) = Box::pin(overlay).await? {
                let fact = fact.ok_or_else(|| not_held("the claim of a supplied edit"))?;
                return Ok(WithCompanions {
                    primary: (entity, fact),
                    companions,
                });
            }
            let (claim, _) = unblocked(me.read(|state| mention::prepare_fact(state, claim))??)?;
            let (events, entity) = me.read(|state| match patch == EntityPatch::default() {
                // A call that names no change to the thing writes nothing of its own:
                // the claim is the whole of it.
                true => entity_named(state, handle.as_str()).map(|entity| (Vec::new(), entity)),
                false => {
                    prepare_update_entity(state, handle.as_str(), &patch, &job::current_actor())
                }
            })??;
            let at = me.clock().now();
            let mut batch = me.begin(events, at, patch.session.as_deref())?;
            let job = job::current().unwrap_or_else(|| jobless_job(&jobless_actor(&claim)));
            let record = Box::pin(batch.admit(&claim, &job)).await?;
            let mut fact = batch.fact(&record)?;
            let mut companions = me.accompany(&mut batch, &fact, companions).await?;
            let landed = crate::request::entity_claim_landed(&entity, &fact);
            me.commit(&batch.events, at, companions.landed(landed), None)
                .await?;
            fact = batch.fact(&record)?;
            me.read(|state| mention::rendered_fact_after(state, &mut fact))??;
            me.read(|state| companions.render(state))??;
            Ok(WithCompanions {
                primary: (entity, fact),
                companions,
            })
        })
        .await
    }

    /// **A thing given another handle.** The reason a rename was let through is kept as a
    /// claim, decided over the State the rename staged: made from the thing as it stands and
    /// the reasons it holds.
    pub async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let (me, to, session) = (self.clone(), to.clone(), session.map(str::to_string));
        let kept_reason = resemblance.kept_reason().map(str::to_string);
        let request = RenameRequest {
            inputs: RenameInputs::current(),
            from: from.clone(),
            to: to.clone(),
            parent,
            day: date,
            token: resemblance.token.map(str::to_string),
            reason: resemblance.reason.map(str::to_string),
        };
        self.guarded(async move {
            me.settled().await?;
            let session = session.as_deref();
            let events =
                me.read(|state| prepare_rename(state, &state.declared_types(), &request))??;
            let object = events.iter().find_map(|event| match event {
                ClaimEvent::ObjectRevised { object, .. } => Some(object.clone()),
                _ => None,
            });
            let at = me.clock().now();
            let mut batch = me.begin(events, at, session)?;
            if let Some(reason) = &kept_reason {
                let object = object.ok_or_else(|| {
                    MemoryError::Store("a rename was admitted for a handle nothing holds".into())
                })?;
                let state = &batch.working.claims;
                let declared = state.declared_types();
                let held = state
                    .fields_served(&object, &declared)
                    .get(memory::guard::TOLD_APART_BY)
                    .cloned();
                let name = state.entity(&to).map(|entity| entity.name);
                let name = name.ok_or_else(|| {
                    MemoryError::Store("the renamed thing is not in the State".into())
                })?;
                let held = held.as_deref();
                let claim = memory::rename_reason::claim(&to, &name, held, reason, date, session);
                let job = jobless_job(&jobless_actor(&claim));
                let kept = Box::pin(batch.admit(&claim, &job)).await;
                kept.map_err(|error| {
                    if_blocked(error, |_| {
                        MemoryError::InvalidFact(
                            "the claim that keeps the reason was blocked".into(),
                        )
                    })
                })?;
            }
            me.commit(&batch.events, at, handle_landed(&to), None)
                .await?;
            me.read(|state| entity_named(state, to.as_str()))?
        })
        .await
    }

    /// **A thing archived**, with the reason it was.
    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        let (me, id, reason) = (self.clone(), id.clone(), reason.to_string());
        let session = session.map(str::to_string);
        self.run(async move {
            me.settled().await?;
            memory::validate_write_subject_in(&me.kinds()?, &id)?;
            let (reason, _) =
                me.read(|state| mention::prepared_reason(state, Some(&reason), false))??;
            let at = me.clock().now();
            let request = ArchiveRequest {
                handle: id.to_string(),
                reason: reason.unwrap_or_default(),
                actor: job::current_actor(),
            };
            let (handle, events) = me.read(|state| {
                let events = prepare_archive(state, &request, at)?;
                Ok::<_, MemoryError>((handle_of_revision(state, &events)?, events))
            })??;
            let events = stamped(events, at, session.as_deref());
            me.commit(&events, at, handle_landed(&handle), None).await?;
            let mut archived = me.read(|state| entity_named(state, handle.as_str()))??;
            if let Some(held) = archived.archived.as_mut() {
                held.reason =
                    me.read(|state| mention::rendered_reason_in(state, &held.reason))??;
            }
            Ok(archived)
        })
        .await
    }

    /// **An archived thing restored**, with the claim that records it when one is kept. What
    /// the restore cleared is part of what it returns, because the claim that records the
    /// restore needs it and a repeat of the call is answered with it.
    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        let (me, id, history) = (self.clone(), id.clone(), history.cloned());
        let session = session.map(str::to_string);
        self.run(async move {
            me.settled().await?;
            let session = session.as_deref();
            let kinds = me.kinds()?;
            memory::validate_write_subject_in(&kinds, &id)?;
            let (handle, events, was) = me.read(|state| {
                let (events, was) = prepare_restore(state, id.as_str(), &job::current_actor())?;
                Ok::<_, MemoryError>((handle_of_revision(state, &events)?, events, was))
            })??;
            let claim = history.map(|history| history.claim(&handle, &was, session));
            if let Some(claim) = &claim {
                memory::validate_new_fact_in(&kinds, claim)?;
            }
            let at = me.clock().now();
            let mut batch = me.begin(events, at, session)?;
            let mut landed = format!(
                "{{\"handle\":{},\"archived_at\":{},\"archived_reason\":{}",
                json_text(handle.as_str()),
                json_text(&was.at.to_string()),
                json_text(&was.reason),
            );
            let mut fact = None;
            if let Some(claim) = &claim {
                let job = jobless_job(&jobless_actor(claim));
                let record = Box::pin(batch.admit(claim, &job)).await;
                let record = record.map_err(|error| {
                    if_blocked(error, |attempted| {
                        MemoryError::InvalidFact(format!(
                            "the claim that records the restore of {attempted} was blocked"
                        ))
                    })
                })?;
                let made = batch.fact(&record)?;
                let address = json_text(&made.address().to_string());
                landed.push_str(&format!(",\"address\":{address}"));
                fact = Some(made);
            }
            landed.push('}');
            me.commit(&batch.events, at, landed, None).await?;
            let entity = me.read(|state| entity_named(state, handle.as_str()))??;
            let was = Archived {
                reason: me.read(|state| mention::rendered_reason_in(state, &was.reason))??,
                ..was
            };
            Ok((entity, was, fact))
        })
        .await
    }

    /// **A merge.** The account of the fold, the places of what it moves and the event that
    /// says who was folded into whom are one batch. The answer names the survivor and the
    /// account as the State holds them after the commit, and how many claims the plan moved
    /// from the duplicate.
    pub async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        let me = self.clone();
        let (folded, survivor, caller) = (folded.clone(), survivor.clone(), caller.clone());
        let (reason, session) = (reason.map(str::to_string), session.map(str::to_string));
        self.run(async move {
            me.settled().await?;
            // The reason is text a reader meets: a mention in it is stored as a mark and one
            // that names nothing is refused before anything is written, as a claim's words are.
            let reason = reason.as_deref();
            let (reason, _) = me.read(|state| mention::prepared_reason(state, reason, true))??;
            // The runs behind the duplicate's claims, so a thought another bot's run wrote
            // takes no seat in the survivor's room.
            let runs = me.run_bots(folded.as_str(), None)?;
            let landed = format!(
                "{{\"folded\":{},\"survivor\":{}}}",
                json_text(folded.as_str()),
                json_text(survivor.as_str())
            );
            let request = MergeRequest {
                folded,
                survivor,
                reason,
                day: date,
                caller,
                runs,
            };
            let at = me.clock().now();
            let (plan, events) = me.read(|state| merge_decided(state, &request, session, at))??;
            me.check_boot(&events, at)?;
            let receipt = receipt(landed);
            // The key the folded role is filed under is taken before the append: a read that
            // fails after it would answer an error for a merge that landed.
            let folded_key = match memory::role_named_by(&request.folded).is_some() {
                true => Some(me.read(|state| patch_write::storage_key_in(state, &plan.folded))?),
                false => None,
            };
            // **The answer is made before the append**, from a copy of the State with the merge
            // applied, as a creation's is: a read that fails after the commit would answer an
            // error for a merge that landed, and a retry would be refused as already merged.
            let account = super::import::record_id(&plan.survivor, &plan.account.0);
            let served = |state: &State| {
                let handle = state.handle(&plan.survivor)?;
                Some((state.entity(&handle)?, state.fact(&account)?))
            };
            let mut staged = me.read(Clone::clone)?;
            for event in &events {
                let _ = staged.apply(event);
            }
            let (mut survivor, mut record) =
                served(&staged).ok_or_else(|| not_held("the merge's survivor or account"))?;
            me.append(receipt, &events, at).await?;
            // The batch has landed. A claim of a seat it writes clears the home of that role,
            // and so does the fold of a role, whose renewal the survivor does not keep.
            me.kept(&events, None).await;
            if let (Some(key), Some(home)) = (&folded_key, &me.lease_home) {
                let _ = home.clear(key).await;
            }
            me.landed(&events).await;
            // **Best effort from here**: the State as it stands after the commit refines the
            // answer, and the answer staged above stands when the State does not answer.
            if let Ok(Some(held)) = me.read(served) {
                (survivor, record) = held;
            }
            let _ = me.read(|state| mention::rendered_fact_after(state, &mut record));
            Ok(Merge {
                survivor,
                folded: request.folded,
                record,
                rehomed: plan.moves.len(),
            })
        })
        .await
    }

    /// **A page replaced.** The answer is the page as a reader is served it.
    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        let (me, entity, prose) = (self.clone(), entity.clone(), prose.to_string());
        let session = session.map(str::to_string);
        self.run(async move {
            me.settled().await?;
            memory::validate_write_subject_in(&me.kinds()?, &entity)?;
            let (text, known) = me.read(|state| mention::resolved_page(state, &prose))??;
            let request = ProseRequest {
                handle: entity.to_string(),
                prose: text,
                actor: job::current_actor(),
            };
            let (handle, events, stored) = me.read(|state| {
                let (events, stored) = prepare_set_prose(state, &request)?;
                Ok::<_, MemoryError>((handle_of_revision(state, &events)?, events, stored))
            })??;
            let at = me.clock().now();
            let events = stamped(events, at, session.as_deref());
            me.commit(&events, at, handle_landed(&handle), None).await?;
            Ok(mention::rendered(&known.kinds, &stored, &known))
        })
        .await
    }
}

/// **The plan of a merge and its events**, decided over `state`. The bot that made the fold
/// is the event's actor, filed under the id it is stored by, as every claim write names its
/// bot.
fn merge_decided(
    state: &State,
    request: &MergeRequest,
    session: Option<String>,
    at: jiff::Timestamp,
) -> Result<(super::MergePlan, Vec<Event<ClaimEvent>>), MemoryError> {
    let plan = prepare_merge(state, &state.declared_types(), request)?;
    let staged = super::merge_staged_events(state, &plan, request, at)?;
    let caller = state.resolve(request.caller.as_str());
    let actor = caller.map_or_else(
        || request.caller.clone(),
        |object| EntityId(state.survivor(object).0.clone()),
    );
    let origin = super::emit::Origin {
        actor: Some(crate::actor::Actor::Bot(actor)),
        run: session,
        written_at: Some(at),
    };
    let merged = super::emit::merge(
        plan.folded.clone(),
        plan.survivor.clone(),
        plan.records.clone(),
        plan.writes.clone(),
        &origin,
    );
    let events = staged
        .into_iter()
        .map(|payload| Event {
            actor: origin.actor.clone(),
            ..live(payload, at, origin.run.clone())
        })
        .chain([merged])
        .collect();
    Ok((plan, events))
}

/// The verbs on claims.
impl Writes {
    /// **A claim captured.**
    pub async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.capture_with_companions(fact, Companions::default())
            .await
            .and_then(|answer| answered(unblocked(answer).map(|written| written.primary)))
    }

    /// Capture the primary and its bookkeeping in one append.
    pub async fn capture_with_companions(
        &self,
        fact: NewFact,
        companions: Companions,
    ) -> Result<Guarded<WithCompanions<Fact>>, MemoryError> {
        let me = self.clone();
        self.guarded(async move {
            memory::owned::refuse_overlay_keys(fact.fields.keys())?;
            me.captured(fact, companions).await
        })
        .await
    }

    /// Check a capture through the same admission as a write, without appending it.
    pub async fn check_capture(&self, fact: NewFact) -> Result<Guarded<()>, MemoryError> {
        memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        let (kinds, at) = (self.kinds()?, self.clock().now());
        let decided = self
            .decide_capture(&self.lent(), &kinds, fact, at)
            .await
            .and_then(|admitted| {
                self.check_boot(&admitted.events, at)?;
                Ok(admitted)
            });
        answered(decided.map(|_| ()))
    }

    /// **A group of claims captured in one append.** Each is decided over the State
    /// with the events of the claims before it applied, so a continuation finds its
    /// heading and a size rule sees the claims already staged; a refusal or a block of
    /// any one commits none.
    pub async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        let me = self.clone();
        self.guarded(async move {
            for fact in &facts {
                memory::owned::refuse_overlay_keys(fact.fields.keys())?;
            }
            if job::current().is_none() {
                return Err(MemoryError::Store(
                    "a capture group has no admission job".into(),
                ));
            }
            me.settled().await?;
            let (kinds, at) = (me.kinds()?, me.clock().now());
            let mut batch = me.begin(Vec::new(), at, None)?;
            let mut written: Vec<Fact> = Vec::with_capacity(facts.len());
            for (index, mut fact) in facts.into_iter().enumerate() {
                if let Some(heading) = continuation_of.get(&index) {
                    let heading = written.get(*heading).ok_or_else(|| {
                        MemoryError::InvalidFact("a continuation must follow its heading".into())
                    })?;
                    fact.fields.insert(
                        memory::document::CONTINUES.to_string(),
                        heading.id.0.clone(),
                    );
                }
                let decided = me.decide_capture(&batch.working, &kinds, fact, at);
                let admitted = Box::pin(decided).await?;
                batch.stage(admitted.events);
                written.push(batch.fact(&admitted.record)?);
            }
            if !batch.events.is_empty() {
                let addresses: Vec<String> = written
                    .iter()
                    .map(|fact| json_text(&fact.address().to_string()))
                    .collect();
                let landed = format!("{{\"addresses\":[{}]}}", addresses.join(","));
                me.commit(&batch.events, at, landed, None).await?;
            }
            me.read(|state| mention::rendered_facts_in(state, &mut written))??;
            Ok(written)
        })
        .await
    }

    /// **A claim edited.** The bot each run belongs to is read from the sessions State.
    ///
    /// **A role's lease** is read from the State, which lays the last renewal over the
    /// claim; a renewal that appends nothing is kept in the heartbeat home in place, and
    /// a write that landed and moved a lease tells the home afterwards ([`after_append`]).
    pub async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        self.update_fact_with_companions(address, patch, caller, Companions::default())
            .await
            .and_then(|answer| answered(unblocked(answer).map(|written| written.primary)))
    }

    /// Edit the primary and its bookkeeping in one append.
    pub async fn update_fact_with_companions(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
        companions: Companions,
    ) -> Result<Guarded<WithCompanions<Fact>>, MemoryError> {
        let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
        self.guarded(async move {
            memory::owned::refuse_overlay_keys_in_patch(&patch)?;
            me.settled().await?;
            if companions.schedule.is_none()
                && companions.clear_due.is_none()
                && companions.review_mark.is_none()
                && companions.chunks.is_empty()
                && let Some(home) = &me.lease_home
                && let Some(renewed) =
                    renew_in_place(home.as_ref(), &me.lent(), &address, &patch).await?
            {
                // The renewal appended nothing: the batch has no events to read the thing
                // from, so it names the role, which is what the layers re-read.
                let touched = vec![renewed.home.clone()];
                let landed = Landed {
                    touched,
                    names_changed: false,
                };
                me.log.watched.landed(&landed).await;
                return Ok(WithCompanions {
                    primary: renewed,
                    companions: CompanionOutcomes::default(),
                });
            }
            let at = me.clock().now();
            let (patched, renewal) = me
                .admit_edit(&me.lent(), &address, patch, &caller, at)
                .await?;
            let landed = patch_write::landed_of(&address);
            let mut batch = me.begin(Vec::new(), at, None)?;
            batch.stage(patched.staged.events);
            let mut stored = batch.fact(&patched.edited)?;
            let mut companions = me.accompany(&mut batch, &stored, companions).await?;
            me.commit(
                &batch.events,
                at,
                companions.landed(landed),
                renewal.as_deref(),
            )
            .await?;
            stored = batch.fact(&patched.edited)?;
            me.read(|state| mention::rendered_fact_after(state, &mut stored))??;
            me.read(|state| companions.render(state))??;
            Ok(WithCompanions {
                primary: stored,
                companions,
            })
        })
        .await
    }

    /// **A retraction**: the claim archived and a dated account written beside it, as one
    /// append.
    pub async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
        let (reason, session) = (reason.map(str::to_string), session.map(str::to_string));
        self.run(async move {
            let retracted = me.retracted(address, reason, date, caller, session, None);
            let (taken_back, _) = retracted.await.map_err(|error| {
                if_blocked(error, |_| {
                    MemoryError::Store(
                        "a retraction with no companion claim was blocked".to_string(),
                    )
                })
            })?;
            Ok(taken_back)
        })
        .await
    }

    /// **The retraction and its companion claim as one append.** A refusal or a block
    /// of the claim returns before the commit, so the retraction is never stored
    /// without it.
    pub async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
        let (reason, session) = (reason.map(str::to_string), session.map(str::to_string));
        self.guarded(async move {
            let claim = Some(claim);
            let (taken_back, claimed) = me
                .retracted(address, reason, date, caller, session, claim)
                .await?;
            let claimed = claimed.ok_or_else(|| not_held("the act committed and its claim"))?;
            Ok((taken_back, claimed))
        })
        .await
    }

    /// **The body of a retraction**, with a companion claim when one is given. A call that
    /// carries no job names no writer for the companion claim, measures no claim and weighs no
    /// boot, as the writes without a job always did.
    async fn retracted(
        &self,
        address: FactAddress,
        reason: Option<String>,
        date: Date,
        caller: EntityId,
        session: Option<String>,
        claim: Option<NewFact>,
    ) -> Result<(Retraction, Option<Fact>), MemoryError> {
        let archive = FactPatch {
            status: Some(memory::FactStatus::Archived),
            session,
            ..FactPatch::default()
        };
        memory::owned::refuse_overlay_keys_in_patch(&archive)?;
        if let Some(claim) = &claim {
            memory::owned::refuse_overlay_keys(claim.fields.keys())?;
        }
        self.settled().await?;
        // **The reason is text a reader meets**, so a mention in it is resolved to the
        // mark of what it names and one that names nothing is refused, as the words of a
        // claim are, before anything is written.
        let reason = reason.as_deref();
        let (reason, _) = self.read(|state| mention::prepared_reason(state, reason, true))??;
        // After the settle: a State the port withholds until it settles answers no read
        // before it.
        if let Some(claim) = &claim {
            memory::validate_new_fact_in(&self.kinds()?, claim)?;
        }
        let job = job::current()
            .unwrap_or_else(|| jobless_job(&crate::actor::Actor::System("retract".into())));
        let runs = self.run_bots(address.home.as_str(), archive.session.as_deref())?;
        let at = self.clock().now();
        let request = patch_write::request_of(&address, archive, &caller, runs);
        let retraction = Some((reason.as_deref(), date));
        let (lent, claim) = (self.lent(), claim.as_ref());
        let decided = patch_write::admit_act(&lent, request, retraction, claim, &job, at);
        let landed = Box::pin(decided).await?;
        let taken_back = format!("{{\"address\":{}}}", json_text(&address.to_string()));
        let mut job = job;
        job.boot = None;
        job::within(
            job,
            self.commit(&landed.staged.events, at, taken_back, None),
        )
        .await?;
        let account = landed.account.as_ref();
        let account = account.ok_or_else(|| not_held("the account of a committed retraction"))?;
        // The facts the answer hands back are rendered as a reader is served them: a claim
        // keeps the marks it was stored with, and the capture's answer renders them.
        let mut facts = Vec::new();
        for record in [&landed.edited, account].into_iter().chain(&landed.claimed) {
            let fact = self.read(|state| state.fact(record))?;
            facts.push(fact.ok_or_else(|| not_held("the act committed and its claim"))?);
        }
        self.read(|state| mention::rendered_facts_in(state, &mut facts))??;
        let mut facts = facts.into_iter();
        let retracted = facts.next().expect("the edited claim");
        let record = facts.next().expect("the account claim");
        Ok((Retraction { retracted, record }, facts.next()))
    }
}

/// The app's events and the declarations.
impl Writes {
    /// **An app's event, its first claim and the spent attempt as one append.** A race for one
    /// attempt is settled by the log: a write the log moved under answers a conflict and is
    /// decided again over what the log holds now, and the winner's attempt is then answered as
    /// a repeat. The server composed the words of the event from values that cannot spell a
    /// handle, so nothing is resolved on the way in.
    pub async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        use crate::app::AppOutcome;
        let me = self.clone();
        self.run(async move {
            memory::owned::refuse_overlay_keys(event.first.fields.keys())?;
            if event.first.subject != event.entity.id {
                return Err(MemoryError::InvalidFact(format!(
                    "the first claim is about {}, and the thing being made is {}",
                    event.first.subject, event.entity.id
                )));
            }
            me.settled().await?;
            memory::validate_new_fact_in(&me.kinds()?, &event.first)?;
            for _ in 0..APP_ATTEMPTS {
                return match Box::pin(me.app_event_once(&event)).await {
                    Err(MemoryError::Conflict) => continue,
                    Err(blocked @ MemoryError::Blocked { .. }) => {
                        Ok(AppOutcome::Landed(Box::new(answered(Err(blocked))?)))
                    }
                    outcome => outcome,
                };
            }
            Err(MemoryError::Conflict)
        })
        .await
    }

    /// **One pass of [`Self::record_app_event`]**: the attempt's row decides before
    /// anything is written, and is written in the batch of the event it records.
    async fn app_event_once(
        &self,
        event: &crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        use crate::app::AppOutcome;
        use crate::request::events::{AppAttempt, AppKey, LedgerEvent};
        self.settled().await?;
        let key = AppKey {
            app_id: event.app.clone(),
            event_key: event.attempt.clone(),
        };
        let spent = self
            .lent()
            .families(|view| view.ledger.app(&key).cloned())?;
        if let Some(attempt) = spent {
            return Ok(match attempt.digest == event.digest {
                true => AppOutcome::Repeat(attempt.landed),
                false => AppOutcome::Conflict,
            });
        }
        let job = match job::current() {
            Some(job) => job,
            None => {
                let app = crate::app::AppId::parse(&event.app)
                    .map_err(|why| MemoryError::InvalidFact(why.to_string()))?;
                jobless_job(&crate::actor::Actor::App(app))
            }
        };
        let new_key = self.free_key()?;
        let (events, entity) =
            self.read(|state| prepare_add_entity(state, &event.entity, &new_key))??;
        let at = self.clock().now();
        let mut batch = self.begin(events, at, event.entity.session.as_deref())?;
        let record = Box::pin(batch.admit(&event.first, &job)).await?;
        let mut fact = batch.fact(&record)?;
        let attempt = LedgerEvent::AppAttemptCommitted(AppAttempt {
            key,
            digest: event.digest.clone(),
            landed: made_landed(&entity.id, &fact),
            written_at: at,
        });
        let members = std::iter::once(Member::Ledger(attempt))
            .chain(batch.events.iter().cloned().map(Member::Claims))
            .collect();
        self.check_boot(&batch.events, at)?;
        let submitted = self.log.port.submit(None, members, at).await;
        submitted.map_err(MemoryError::from)?;
        self.landed(&batch.events).await;
        self.read(|state| mention::rendered_fact_after(state, &mut fact))??;
        Ok(AppOutcome::Landed(Box::new(Guarded::Written((
            entity, fact,
        )))))
    }

    pub async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError> {
        self.declare(declared, by_session, None)
            .await
            .map(|change| change.declared)
    }

    /// A caller's declaration judges fold changes inside the writer's queued job.
    pub async fn declare_type_with_override(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
        token: Option<String>,
        reason: Option<String>,
    ) -> Result<TypeDeclaration, MemoryError> {
        self.declare(declared, by_session, Some(FoldOverride { token, reason }))
            .await
    }

    /// **A declaration as one append**, with the id of the call spent in the batch. A
    /// declaration the State already holds appends nothing and answers as landed.
    async fn declare(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
        override_words: Option<FoldOverride>,
    ) -> Result<TypeDeclaration, MemoryError> {
        let (me, session) = (self.clone(), by_session.map(str::to_string));
        self.run(async move {
            me.settled().await?;
            let at = me.clock().now();
            let kinds = me.kinds()?;
            let (mut declared, mut moved) = (declared, Vec::new());
            // Validate before the override; shipped and numbering refusals follow it.
            if let Some(FoldOverride { token, reason }) = &override_words {
                types::validate_type_in(&kinds, &declared)?;
                declared = declared.normalized();
                moved = me.read(|state| type_change::fold_moves_on_held_keys(state, &declared))?;
                let expected = type_change::fold_move_token(&declared, &moved);
                let (token, reason) = (token.as_deref(), reason.as_deref());
                if !moved.is_empty()
                    && (token != Some(expected.as_str())
                        || memory::guard::kept_override_reason(token, reason).is_none())
                {
                    return Err(MemoryError::RefusalForFoldMoves {
                        incoming: Box::new(declared),
                        moved,
                        token: expected,
                        reason_owed: token.is_some()
                            && reason.is_none_or(|reason| reason.trim().is_empty()),
                    });
                }
            }
            let (declared, events) = me.read(|state| {
                type_change::prepare_declare_type(state, &declared, &kinds, at, session)
            })??;
            let receipt = receipt(format!("{{\"name\":{}}}", json_text(&declared.name)));
            // A declaration the State holds makes no event: with no id to spend there is
            // nothing to append, and the call answers as landed.
            if !events.is_empty() || receipt.is_some() {
                me.append(receipt, &events, at).await?;
                me.landed(&events).await;
            }
            Ok(TypeDeclaration { declared, moved })
        })
        .await
    }
}

#[cfg(test)]
mod companion_tests;
