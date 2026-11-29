//! **The memory writes, through one handle.**
//!
//! A [`Writes`] is the twin of [`Reads`](super::Reads): a concrete, cheaply cloned
//! handle that a caller names instead of the whole memory port. Each write it offers
//! keeps the port's name, argument types and [`MemoryError`] result, so a caller
//! changes its type and nothing else, and a write answers, stamps its receipt and maps
//! its errors exactly as the port's does.
//!
//! **No new write path.** The handle submits through what the port's write methods do
//! today. STEP 5a of the memory track moves the bodies of those methods behind it and
//! leaves the port calling the handle; until that lands, the handle calls the port, so
//! the callers can move onto it first (5b).

use std::sync::Arc;

use jiff::civil::Date;

use super::after_append::{AfterAppend, CallOutcome, Finished, Landed, touched_by};
use super::capture_write::{Lent, StateView, admit_fact, jobless_actor, jobless_job};
use super::entity_write::{
    ArchiveRequest, EntityRefusal, ProseRequest, entity_named, is_supplied_handle,
    prepare_add_entity, prepare_archive, prepare_overlay_edit, prepare_restore, prepare_set_prose,
    prepare_update_entity,
};
use super::import::live;
use super::lease_home::{LeaseHome, after_append, renew_in_place, renewal_moment};
use super::patch_write;
use super::type_change::{FoldOverride, TypeDeclaration};
use super::{
    ClaimEvent, Declined, MergeRequest, RenameInputs, RenameRequest, State, WritePort, job,
    prepare_merge, prepare_rename,
};
use crate::clock::Clock;
use crate::log::{Event, ObjectId};
use crate::memory::mention::{self, roster::NameSource};
use crate::memory::must::MustVerdict;
use crate::memory::{
    self as memory, Archived, Entity, EntityId, EntityPatch, Fact, FactAddress, FactPatch, Guarded,
    MemoryError, Merge, NewEntity, NewFact, Retraction, types,
};

/// **A cheap handle on the memory writes.** Cloning it shares the one write path.
#[derive(Clone)]
pub struct Writes {
    /// The log a moved verb decides over and commits to.
    log: Option<LogPath>,
}

/// **What a case hands the log to refuse a claim with**: asked of each claim of a capture.
#[cfg(any(test, feature = "testing"))]
pub type MustDecision = Arc<dyn Fn(&NewFact) -> Result<(), MemoryError> + Send + Sync>;

/// The log a write body reaches, and the clock it stamps with.
#[derive(Clone)]
struct LogPath {
    port: Arc<dyn WritePort>,
    clock: Clock,
    /// **A clock a case moves between two writes.** When it is held, the log path reads the
    /// clock from it at each write, and the fixed `clock` is the one it was made with.
    hand: Option<Arc<std::sync::Mutex<Clock>>>,
    /// Which bot each run belongs to, for a capture that carries no job.
    // TEMPORARY(9.3.6) `q-936-sessions-as-events`: sessions reach the log then, and the door reads the State.
    run_bots: Option<Arc<job::RunBotsMeasure>>,
    /// Where what the rules of the declared types found besides a refusal goes: the
    /// domain logs nothing, so the layer that can log tells the handle where.
    // TEMPORARY: retires when the verdict is written as an event beside the claim and
    // no layer has to log it; no release carries that yet.
    must_reporter: Option<Arc<dyn Fn(MustVerdict) + Send + Sync>>,
    /// **A refusal a case makes the log's rules give a claim**, asked of each claim of a
    /// capture before it is decided: the override-token flow of a verb runs on the refusal as
    /// it runs on one a rule gives. A type's `must` is not judged on this path while it is
    /// off, so a case that needs a rule to refuse hands the judge here. Compiled with the
    /// `testing` feature alone.
    #[cfg(any(test, feature = "testing"))]
    must_decision: Option<MustDecision>,
    /// HEARTBEAT (rule 743): where a role's renewals are kept, which a write that
    /// moves a lease tells after its batch has landed.
    lease_home: Option<Arc<dyn LeaseHome>>,
    /// Where a key for a new thing comes from. A value, so a case can supply a draw
    /// that collides and watch the retry.
    draw: Arc<dyn Fn() -> String + Send + Sync>,
    /// Where a log-path verb is run, so that its settle, its decision and its append are
    /// one step of the writer and a second verb sees the first.
    serial: Option<Serial>,
    /// The layers that follow the log, told once for each write that landed.
    after: Vec<Arc<dyn AfterAppend>>,
}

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

/// **How a verb's answer ended the call**, the way the observed store reads it.
trait Answered {
    fn ended(&self) -> CallOutcome;
}

impl<T> Answered for Result<T, MemoryError> {
    fn ended(&self) -> CallOutcome {
        match self {
            Ok(_) => CallOutcome::Ok,
            Err(MemoryError::Store(_)) => CallOutcome::StoreError,
            Err(_) => CallOutcome::Refused,
        }
    }
}

/// **One call of a verb on the log path**: which verb, and when it began.
struct Call {
    verb: &'static str,
    began: std::time::Instant,
}

/// How many passes a race for one app attempt may take before the write gives up.
const APP_ATTEMPTS: usize = 3;

/// The length of a key drawn for a new thing.
const KEY_LEN: usize = 6;
/// How many draws a new key may take before the write gives up.
const KEY_ATTEMPTS: usize = 64;

impl LogPath {
    /// The clock this write stamps with: the hand's, when a case holds one.
    fn clock(&self) -> Clock {
        match &self.hand {
            Some(hand) => *hand.lock().expect("the hand of the clock is not poisoned"),
            None => self.clock,
        }
    }

    fn new(port: Arc<dyn WritePort>, clock: Clock) -> LogPath {
        LogPath {
            port,
            clock,
            hand: None,
            run_bots: None,
            must_reporter: None,
            #[cfg(any(test, feature = "testing"))]
            must_decision: None,
            lease_home: None,
            draw: Arc::new(|| crate::handle::draw(KEY_LEN)),
            serial: None,
            after: Vec::new(),
        }
    }

    /// Run `read` over the State the log holds, or say the State cannot answer.
    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Result<T, MemoryError> {
        Lent(self.port.as_ref()).view(read)
    }

    /// **The kinds the State holds**, and no others. A State no reconcile has filled with
    /// kinds declares none, and an empty set refuses every write as an unseeded store:
    /// the kinds this process has seen declared are not a stand-in for them.
    fn kinds(&self) -> Result<memory::kinds::KindSet, MemoryError> {
        Ok(memory::kinds::KindSet::new(
            self.read(|state| state.declared_kinds())?,
        ))
    }

    /// The refusal a case made the rules give this claim, when it made one. The one place the
    /// decision is asked.
    #[inline]
    fn refused_by_the_case(&self, _fact: &NewFact) -> Result<(), MemoryError> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(decide) = &self.must_decision {
            decide(_fact)?;
        }
        Ok(())
    }

    /// **Begin a call on the log path**: settle the State, and note the moment the verb
    /// began, which the layers that follow the log are told it took.
    async fn entered(&self, verb: &'static str) -> Result<Call, MemoryError> {
        self.port.settle().await?;
        Ok(Call {
            verb,
            began: std::time::Instant::now(),
        })
    }

    /// **Tell the layers that follow the log that a write landed.** It runs after the
    /// append and the heartbeat home, so a layer reads the State and the home as the
    /// caller will; it is never called for a write that did not land.
    async fn landed(&self, call: &Call, events: &[Event<ClaimEvent>]) {
        if self.after.is_empty() {
            return;
        }
        let Ok((touched, names_changed)) = self.read(|state| touched_by(state, events)) else {
            return;
        };
        self.told(call, touched, names_changed).await;
    }

    /// **Tell the layers that follow the log which things a write touched.** A write that
    /// appended nothing, a plain renewal of a role's lease, names what it touched itself.
    async fn told(&self, call: &Call, touched: Vec<EntityId>, names_changed: bool) {
        if self.after.is_empty() {
            return;
        }
        let landed = Landed {
            verb: call.verb,
            touched,
            names_changed,
            elapsed: call.began.elapsed(),
        };
        for hook in &self.after {
            hook.landed(&landed).await;
        }
    }

    /// **What follows a landed batch, in the one order**: the heartbeat home first, then the
    /// layers that follow the log, so a layer reads the home as the caller will. Every verb
    /// that appends calls this and nothing else after its append; the call has landed, so
    /// neither step fails it.
    async fn after_the_append(
        &self,
        call: &Call,
        events: &[super::Event<super::ClaimEvent>],
        renewal: Option<&str>,
    ) {
        self.kept(events, renewal).await;
        self.landed(call, events).await;
    }

    /// **Tell the heartbeat home what a landed batch did to the leases it moved.** The
    /// call has landed: a home that cannot be written does not fail it.
    async fn kept(&self, events: &[super::Event<super::ClaimEvent>], renewal: Option<&str>) {
        if let Some(home) = &self.lease_home {
            after_append(home.as_ref(), &Lent(self.port.as_ref()), events, renewal).await;
        }
    }

    /// **A retraction**, with a companion claim when one is given: the claim archived
    /// and its account written beside it, decided over the claims State and committed
    /// as one append.
    async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: Option<NewFact>,
    ) -> Result<Guarded<(Retraction, Option<Fact>)>, MemoryError> {
        // Boxed: the decision's future is large, and every caller of the verb holds it.
        Box::pin(async move {
            let archive = FactPatch {
                status: Some(memory::FactStatus::Archived),
                session: session.map(str::to_string),
                ..FactPatch::default()
            };
            memory::owned::refuse_overlay_keys_in_patch(&archive)?;
            if let Some(claim) = &claim {
                memory::owned::refuse_overlay_keys(claim.fields.keys())?;
            }
            let call = self.entered("retract").await?;
            // **The reason is text a reader meets**, so a mention in it is resolved to the
            // mark of what it names and one that names nothing is refused, as the words of a
            // claim are, before anything is written.
            let (reason, _) = Box::pin(mention::prepared_reason(self, reason, true)).await?;
            let reason = reason.as_deref();
            // After the settle: a State the port withholds until it settles answers no read
            // before it.
            if let Some(claim) = &claim {
                memory::validate_new_fact_in(&self.kinds()?, claim)?;
            }
            // A call that carries no job names no writer for the companion claim,
            // measures no claim and weighs no boot, as the writes without a job always did.
            let job = job::current().unwrap_or_else(|| {
                let mut jobless = jobless_job(&crate::actor::Actor::System("retract".into()));
                if let Some(run_bots) = &self.run_bots {
                    jobless.run_bots = Arc::clone(run_bots);
                }
                jobless
            });
            let mut asked = self.read(|state| state.first_runs_on(address.home.as_str()))?;
            asked.extend(archive.session.clone().map(crate::log::RunId));
            let runs = match (&self.run_bots, asked.is_empty()) {
                (Some(run_bots), false) => run_bots(asked.into_iter().collect()).await?,
                _ => Default::default(),
            };
            let (reason, _) = mention::prepared_reason(self, reason, true).await?;
            let at = self.clock().now();
            let request = patch_write::request_of(
                address,
                archive,
                caller,
                runs,
                self.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            let landed = match patch_write::admit_act(
                &Lent(self.port.as_ref()),
                request,
                Some((reason.as_deref(), date)),
                claim.as_ref(),
                &job,
                at,
            )
            .await?
            {
                Ok(landed) => landed,
                Err(Declined::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
                Err(Declined::Refused(error)) => return Err(error),
            };
            if let Some(report) = &self.must_reporter {
                report(landed.verdict);
            }
            // The id of the call is spent in the batch of the write, once the write is
            // decided: a refusal or a block before this point leaves the id unspent.
            let receipt = crate::request::take().map(|reservation| {
                let taken_back = format!(
                    "{{\"address\":{}}}",
                    crate::request::json_text(&address.to_string())
                );
                (reservation, taken_back)
            });
            self.port
                .submit(receipt, Vec::new(), landed.staged.events.clone(), at)
                .await?;
            self.after_the_append(&call, &landed.staged.events, None)
                .await;
            let held = |record: &crate::log::RecordId| {
                self.read(|state| state.fact(record))?.ok_or_else(|| {
                    MemoryError::Store("the act committed and its claim is not held".to_string())
                })
            };
            let (Some(account), edited) = (landed.account.as_ref(), &landed.edited) else {
                return Err(MemoryError::Store(
                    "the retraction committed and its account is not held".to_string(),
                ));
            };
            // The facts the answer hands back are rendered as a reader is served them: a claim
            // keeps the marks it was stored with, and the capture's answer renders them.
            let mut answered = vec![held(edited)?, held(account)?];
            answered.extend(landed.claimed.as_ref().map(held).transpose()?);
            Box::pin(mention::rendered_facts_in(self, &mut answered)).await?;
            let mut answered = answered.into_iter();
            let (retracted, record) = (
                answered.next().expect("the edited claim"),
                answered.next().expect("the account claim"),
            );
            Ok(Guarded::Written((
                Retraction { retracted, record },
                answered.next(),
            )))
        })
        .await
    }

    /// **The job a capture that carries none is decided under.**
    fn jobless_for(&self, fact: &NewFact) -> job::CaptureJob {
        let mut job = jobless_job(&jobless_actor(fact));
        if let Some(run_bots) = &self.run_bots {
            job.run_bots = Arc::clone(run_bots);
        }
        job
    }
}

/// The names a write's text mentions are read from the State the log holds.
#[async_trait::async_trait]
impl NameSource for LogPath {
    async fn names(&self, wanted: &memory::Wanted) -> Result<Option<memory::Names>, MemoryError> {
        self.read(|state| Some(state.names_read(wanted)))
    }

    async fn kind_set(&self) -> Result<memory::kinds::KindSet, MemoryError> {
        self.kinds()
    }

    async fn declared_types(&self) -> Result<Vec<types::DeclaredType>, MemoryError> {
        self.read(|state| state.declared_types_shared().as_ref().clone())
    }

    async fn stored_chain(
        &self,
        address: &FactAddress,
    ) -> Result<Vec<memory::ClaimWrite>, MemoryError> {
        self.read(|state| super::reads_handle::stored_chain_in(state, address))?
    }
}

impl LogPath {
    /// **Commit what a decision admitted as one append.** The id of the call is spent
    /// in the same batch, with `landed` as the answer a repeat of the call is given: a
    /// refusal before this point leaves the id unspent.
    async fn commit(
        &self,
        call: &Call,
        events: Vec<ClaimEvent>,
        at: jiff::Timestamp,
        session: Option<&str>,
        landed: String,
    ) -> Result<(), MemoryError> {
        let events: Vec<Event<ClaimEvent>> = events
            .into_iter()
            .map(|payload| live(payload, at, session.map(str::to_string)))
            .collect();
        let receipt = crate::request::take().map(|reservation| (reservation, landed));
        self.port
            .submit(receipt, Vec::new(), events.clone(), at)
            .await?;
        self.after_the_append(call, &events, None).await;
        Ok(())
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
}

/// **What a repeat of a call that wrote one thing is answered**: the handle it wrote.
fn handle_landed(handle: &EntityId) -> String {
    format!(
        "{{\"handle\":{}}}",
        crate::request::json_text(handle.as_str())
    )
}

/// **A write that decides a claim beside its entity events.** The claim is decided over
/// a copy of the State with the events decided before it applied, so it finds the thing
/// the write made or changed; the batch commits as one append or not at all.
struct Batch {
    working: State,
    events: Vec<Event<ClaimEvent>>,
    at: jiff::Timestamp,
}

impl Batch {
    /// **Decide `claim` over the State the batch holds**, and stage its events. The
    /// record it made is answered; a block or a refusal stages nothing.
    async fn admit(
        &mut self,
        claim: &NewFact,
        job: &job::CaptureJob,
    ) -> Result<Result<super::RecordId, Declined>, MemoryError> {
        match admit_fact(&self.working, claim, job, self.at).await? {
            Ok(admitted) => {
                for event in &admitted.events {
                    let _ = self.working.apply(event);
                }
                self.events.extend(admitted.events);
                Ok(Ok(admitted.record))
            }
            Err(declined) => Ok(Err(declined)),
        }
    }

    /// The claim a record made, as the batch holds it.
    fn fact(&self, record: &super::RecordId) -> Result<Fact, MemoryError> {
        self.working
            .fact(record)
            .ok_or_else(|| MemoryError::Store("an admitted claim is not held".to_string()))
    }
}

impl LogPath {
    /// **Begin a batch with the entity events a decision admitted**, applied to a copy
    /// of the State.
    fn begin(
        &self,
        entity_events: Vec<ClaimEvent>,
        at: jiff::Timestamp,
        session: Option<&str>,
    ) -> Result<Batch, MemoryError> {
        let mut working = self.read(Clone::clone)?;
        let events: Vec<Event<ClaimEvent>> = entity_events
            .into_iter()
            .map(|payload| live(payload, at, session.map(str::to_string)))
            .collect();
        for event in &events {
            let _ = working.apply(event);
        }
        Ok(Batch {
            working,
            events,
            at,
        })
    }

    /// **Commit a batch as one append**, spending the id of the call with `landed`.
    async fn finish(&self, call: &Call, batch: &Batch, landed: String) -> Result<(), MemoryError> {
        let receipt = crate::request::take().map(|reservation| (reservation, landed));
        self.port
            .submit(receipt, Vec::new(), batch.events.clone(), batch.at)
            .await?;
        self.after_the_append(call, &batch.events, None).await;
        Ok(())
    }
}

/// The handle the object an admitted decision revised wears now.
fn handle_of_revision(state: &State, events: &[ClaimEvent]) -> Option<EntityId> {
    events.iter().find_map(|event| match event {
        ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
        _ => None,
    })
}

impl Writes {
    /// **The handle over the log alone**: a verb that has moved behind the log port
    /// decides over its State and commits through it, and one that has not answers a
    /// store error naming it.
    pub fn over_log(port: Arc<dyn WritePort>, clock: Clock) -> Writes {
        Writes {
            log: Some(LogPath::new(port, clock)),
        }
    }

    /// **Stamp with a clock a case moves.** The handle reads the clock from `hand` at each
    /// write, so a case that moves the hand between two writes has them stamped on two days.
    pub fn on_a_clock_that_moves(mut self, hand: Arc<std::sync::Mutex<Clock>>) -> Writes {
        if let Some(log) = &mut self.log {
            log.hand = Some(hand);
        }
        self
    }

    /// **Tell the log path which bot each run belongs to**, for a capture that
    /// carries no job: a lookup that fails refuses the write (rule 130).
    // TEMPORARY(9.3.6) `q-936-sessions-as-events`: sessions reach the log then, and the door reads the State.
    pub fn with_run_bots(mut self, run_bots: Arc<job::RunBotsMeasure>) -> Writes {
        if let Some(log) = &mut self.log {
            log.run_bots = Some(run_bots);
        }
        self
    }

    /// **Tell the log path where a role's renewals are kept** (HEARTBEAT, rule 743). A
    /// handle with none writes a role's claim to the log and keeps no home.
    pub fn with_lease_home(mut self, home: Arc<dyn LeaseHome>) -> Writes {
        if let Some(log) = &mut self.log {
            log.lease_home = Some(home);
        }
        self
    }

    /// **Tell the log path which layer follows the log**: it is told once for each write
    /// that landed, after the append, with the things the write touched. A handle may
    /// carry several.
    pub fn with_after_append(mut self, hook: Arc<dyn AfterAppend>) -> Writes {
        if let Some(log) = &mut self.log {
            log.after.push(hook);
        }
        self
    }

    /// **Make the log's rules refuse the claims `decide` refuses**, asked of each claim of a
    /// capture before it is decided. A refusal it answers is the capture's own, so a verb that
    /// lifts a refusal with a token and a reason runs on it as on a rule's. A no-op for a
    /// handle that holds no log. For a case: compiled with the `testing` feature alone.
    #[cfg(any(test, feature = "testing"))]
    pub fn with_must_decision(mut self, decide: MustDecision) -> Writes {
        if let Some(log) = &mut self.log {
            log.must_decision = Some(decide);
        }
        self
    }

    /// **Tell the log path where the findings of the declared types' rules go**: a
    /// rule that cannot be read, and a claim a written reason lifted (rule 545).
    pub fn with_must_reporter(mut self, report: Arc<dyn Fn(MustVerdict) + Send + Sync>) -> Writes {
        if let Some(log) = &mut self.log {
            log.must_reporter = Some(report);
        }
        self
    }

    /// This handle with another source of keys for new things. A no-op for a handle
    /// that holds no log.
    pub fn drawing(mut self, draw: Arc<dyn Fn() -> String + Send + Sync>) -> Writes {
        if let Some(log) = &mut self.log {
            log.draw = draw;
        }
        self
    }

    /// **Run every verb of the log path in `serial`**, the writer's queue, with an owned
    /// copy of its call. A handle with none runs a verb in the task that called it.
    pub fn serialised_by(mut self, serial: Serial) -> Writes {
        if let Some(log) = &mut self.log {
            log.serial = Some(serial);
        }
        self
    }

    /// **Whether a verb of the log path enters the writer's queue**, and a refusal of a
    /// handle that was built wrongly: a log whose port has to run in the writer's queue
    /// and a handle that holds no runner. Such a verb would be refused from inside the
    /// store, so it is refused here, before the port is asked anything.
    fn runs_serially(&self) -> Result<bool, MemoryError> {
        let Some(log) = &self.log else {
            return Ok(false);
        };
        if log.serial.is_none() && log.port.needs_the_writer() {
            return Err(MemoryError::Store(
                "this handle commits through the writer's log and holds no runner: build it \
                 with serialised_by"
                    .to_string(),
            ));
        }
        Ok(log.serial.is_some())
    }

    /// **A call of a verb, counted by the layers that follow the log**: how long it took and how
    /// it ended. A handle with no log counts nothing; the stack under it counts its own.
    async fn counted<T: Answered>(
        &self,
        verb: &'static str,
        work: impl std::future::Future<Output = T>,
    ) -> T {
        let began = std::time::Instant::now();
        let answer = work.await;
        self.finished(verb, answer.ended(), began.elapsed()).await;
        answer
    }

    /// [`Self::counted`], with the work entered through the writer's queue.
    async fn counted_serially<T: Answered + Send + 'static>(
        &self,
        verb: &'static str,
        work: impl std::future::Future<Output = T> + Send + 'static,
    ) -> T {
        let began = std::time::Instant::now();
        let answer = self.serially(work).await;
        self.finished(verb, answer.ended(), began.elapsed()).await;
        answer
    }

    async fn finished(
        &self,
        verb: &'static str,
        outcome: CallOutcome,
        elapsed: std::time::Duration,
    ) {
        if let Some(log) = &self.log {
            let finished = Finished {
                verb,
                outcome,
                elapsed,
            };
            for hook in &log.after {
                hook.finished(&finished).await;
            }
        }
    }

    /// **The one place a log-path verb enters the writer's queue**, with the call it owns.
    async fn serially<T: Send + 'static>(
        &self,
        work: impl std::future::Future<Output = T> + Send + 'static,
    ) -> T {
        let serial = self.log.as_ref().and_then(|log| log.serial.as_ref());
        crate::log::command::serially(serial, work).await
    }

    // ── entities ──────────────────────────────────────────────────────────

    /// **add_entity, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::add_entity_in`].
    pub async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            return self
                .counted_serially(
                    "add_entity",
                    Box::pin(async move { me.add_entity_in(new).await }),
                )
                .await;
        }
        self.counted("add_entity", Box::pin(self.add_entity_in(new)))
            .await
    }

    /// **A creation decided over the claims State and committed as one append.** The
    /// key is drawn free in the State; a name the guard blocks answers the block and
    /// appends nothing.
    async fn add_entity_in(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("add_entity").await?;
        let key = log.free_key()?;
        let (events, entity) = match log.read(|state| prepare_add_entity(state, &new, &key))? {
            Ok(decided) => decided,
            Err(EntityRefusal::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted: EntityId(attempted),
                    candidates,
                });
            }
            Err(refused) => return Err(refused.error()),
        };
        let landed = handle_landed(&entity.id);
        log.commit(
            &call,
            events,
            log.clock().now(),
            new.session.as_deref(),
            landed,
        )
        .await?;
        Ok(Guarded::Written(entity))
    }

    /// **add_entity_with_first_claim, entered through the writer's queue when the handle
    /// holds one**; the body is [`Self::add_entity_with_first_claim_in`].
    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            return self
                .counted_serially(
                    "add_entity_with_first_claim",
                    Box::pin(async move { me.add_entity_with_first_claim_in(new, first).await }),
                )
                .await;
        }
        self.counted(
            "add_entity_with_first_claim",
            Box::pin(self.add_entity_with_first_claim_in(new, first)),
        )
        .await
    }

    /// **A creation and its first claim, decided over the claims State and committed as
    /// one append.** The claim is decided over the State the creation staged; a block of
    /// either creates nothing. The engine's own records written beside it are decided
    /// under the engine's job, after it.
    async fn add_entity_with_first_claim_in(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        Box::pin(async move {
            memory::owned::refuse_overlay_keys(first.fields.keys())?;
            if first.subject != new.id {
                return Err(MemoryError::InvalidFact(format!(
                    "the first claim is about {}, and the thing being made is {}",
                    first.subject, new.id
                )));
            }
            let mut first = first;
            let also = std::mem::take(&mut first.also_written);
            let call = log.entered("add_entity_with_first_claim").await?;
            let kinds = log.kinds()?;
            for record in &also {
                if record.subject != new.id {
                    return Err(MemoryError::InvalidFact(format!(
                        "a record written with the first claim is about {}, and the thing being made is {}",
                        record.subject, new.id
                    )));
                }
                memory::validate_new_fact_in(&kinds, record)?;
            }
            memory::validate_new_fact_in(&kinds, &first)?;
            let (first, _) = match Box::pin(mention::prepare_fact(log, first)).await? {
                Guarded::Written(prepared) => prepared,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
            };
            let key = log.free_key()?;
            let (events, entity) = match log.read(|state| prepare_add_entity(state, &new, &key))? {
                Ok(decided) => decided,
                Err(EntityRefusal::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted: EntityId(attempted),
                        candidates,
                    });
                }
                Err(refused) => return Err(refused.error()),
            };
            let at = log.clock().now();
            let mut batch = log.begin(events, at, new.session.as_deref())?;
            let job = job::current().unwrap_or_else(|| log.jobless_for(&first));
            let engine = jobless_job(&crate::actor::Actor::System("first_claim".into()));
            let mut landed = None;
            for (position, record) in std::iter::once(&first).chain(&also).enumerate() {
                let under = if position == 0 { &job } else { &engine };
                match Box::pin(batch.admit(record, under)).await? {
                    Ok(made) if position == 0 => landed = Some(made),
                    Ok(_) => {}
                    Err(Declined::Blocked {
                        attempted,
                        candidates,
                    }) => {
                        return Ok(Guarded::Blocked {
                            attempted,
                            candidates,
                        });
                    }
                    Err(Declined::Refused(error)) => return Err(error),
                }
            }
            let record = landed
                .ok_or_else(|| MemoryError::Store("an admitted first claim is not held".into()))?;
            let mut fact = batch.fact(&record)?;
            let landed = format!(
                "{{\"handle\":{},\"address\":{}}}",
                crate::request::json_text(entity.id.as_str()),
                crate::request::json_text(&fact.address().to_string()),
            );
            log.finish(&call, &batch, landed).await?;
            Box::pin(mention::rendered_fact_after(log, &mut fact)).await?;
            Ok(Guarded::Written((entity, fact)))
        })
        .await
    }

    /// **update_entity, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::update_entity_in`].
    pub async fn update_entity(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        if self.runs_serially()? {
            let (me, handle) = (self.clone(), handle.clone());
            return self
                .counted_serially(
                    "update_entity",
                    Box::pin(async move { me.update_entity_in(&handle, patch).await }),
                )
                .await;
        }
        self.counted(
            "update_entity",
            Box::pin(self.update_entity_in(handle, patch)),
        )
        .await
    }

    async fn update_entity_in(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("update_entity").await?;
        memory::validate_write_subject_in(&log.kinds()?, handle)?;
        // A record the build supplies is edited as one claim's settings (rule 508),
        // which is a claim write decided over the State.
        if let Some(done) = self.overlay_write(log, handle, &patch, None).await? {
            return Ok(match done {
                Guarded::Written((entity, _)) => Guarded::Written(entity),
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
            });
        }
        let at = log.clock().now();
        let session = patch.session.clone();
        let (events, entity) = match log.read(|state| {
            prepare_update_entity(state, handle.as_str(), &patch, &job::current_actor())
        })? {
            Ok(decided) => decided,
            Err(EntityRefusal::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted: EntityId(attempted),
                    candidates,
                });
            }
            Err(refused) => return Err(refused.error()),
        };
        let landed = handle_landed(&entity.id);
        log.commit(&call, events, at, session.as_deref(), landed)
            .await?;
        Ok(Guarded::Written(entity))
    }

    /// **update_entity_with_claim, entered through the writer's queue when the handle
    /// holds one**; the body is [`Self::update_entity_with_claim_in`].
    pub async fn update_entity_with_claim(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        if self.runs_serially()? {
            let (me, handle) = (self.clone(), handle.clone());
            return self
                .counted_serially(
                    "update_entity_with_claim",
                    Box::pin(
                        async move { me.update_entity_with_claim_in(&handle, patch, claim).await },
                    ),
                )
                .await;
        }
        self.counted(
            "update_entity_with_claim",
            Box::pin(self.update_entity_with_claim_in(handle, patch, claim)),
        )
        .await
    }

    /// **An edit of a thing and a claim about it, decided over the claims State and
    /// committed as one append.** The claim is decided over the State the edit staged; a
    /// block of either writes neither. An edit of a record the build supplies is a claim
    /// write of its own, decided on the overlay.
    async fn update_entity_with_claim_in(
        &self,
        handle: &EntityId,
        patch: EntityPatch,
        claim: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        Box::pin(async move {
            memory::owned::refuse_overlay_keys(claim.fields.keys())?;
            let call = log.entered("update_entity_with_claim").await?;
            let kinds = log.kinds()?;
            memory::validate_write_subject_in(&kinds, handle)?;
            if claim.subject != *handle {
                return Err(MemoryError::InvalidFact(format!(
                    "the claim is about {}, and the thing being edited is {handle}",
                    claim.subject
                )));
            }
            memory::validate_new_fact_in(&kinds, &claim)?;
            if let Some(done) = self
                .overlay_write(log, handle, &patch, Some(claim.clone()))
                .await?
            {
                return Ok(match done {
                    Guarded::Written((entity, Some(fact))) => Guarded::Written((entity, fact)),
                    Guarded::Written((_, None)) => {
                        return Err(MemoryError::Store(
                            "the claim of a supplied edit was not written".to_string(),
                        ));
                    }
                    Guarded::Blocked {
                        attempted,
                        candidates,
                    } => Guarded::Blocked {
                        attempted,
                        candidates,
                    },
                });
            }
            let (claim, _) = match Box::pin(mention::prepare_fact(log, claim)).await? {
                Guarded::Written(prepared) => prepared,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
            };
            let session = patch.session.clone();
            let (events, entity) = if patch == EntityPatch::default() {
                // A call that names no change to the thing writes nothing of its own:
                // the claim is the whole of it.
                let entity = log
                    .read(|state| entity_named(state, handle.as_str()))?
                    .map_err(EntityRefusal::error)?;
                (Vec::new(), entity)
            } else {
                match log.read(|state| {
                    prepare_update_entity(state, handle.as_str(), &patch, &job::current_actor())
                })? {
                    Ok(decided) => decided,
                    Err(EntityRefusal::Blocked {
                        attempted,
                        candidates,
                    }) => {
                        return Ok(Guarded::Blocked {
                            attempted: EntityId(attempted),
                            candidates,
                        });
                    }
                    Err(refused) => return Err(refused.error()),
                }
            };
            let at = log.clock().now();
            let mut batch = log.begin(events, at, session.as_deref())?;
            let job = job::current().unwrap_or_else(|| log.jobless_for(&claim));
            let record = match Box::pin(batch.admit(&claim, &job)).await? {
                Ok(record) => record,
                Err(Declined::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
                Err(Declined::Refused(error)) => return Err(error),
            };
            let mut fact = batch.fact(&record)?;
            log.finish(
                &call,
                &batch,
                crate::request::entity_claim_landed(&entity, &fact),
            )
            .await?;
            Box::pin(mention::rendered_fact_after(log, &mut fact)).await?;
            Ok(Guarded::Written((entity, fact)))
        })
        .await
    }

    /// **rename_entity, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::rename_entity_in`].
    pub async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        if self.runs_serially()? {
            let (me, from, to) = (self.clone(), from.clone(), to.clone());
            let token = resemblance.token.map(str::to_string);
            let reason = resemblance.reason.map(str::to_string);
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "rename_entity",
                    Box::pin(async move {
                        let resemblance = memory::Override {
                            token: token.as_deref(),
                            reason: reason.as_deref(),
                        };
                        me.rename_entity_in(
                            &from,
                            &to,
                            parent,
                            date,
                            resemblance,
                            session.as_deref(),
                        )
                        .await
                    }),
                )
                .await;
        }
        self.counted(
            "rename_entity",
            Box::pin(self.rename_entity_in(from, to, parent, date, resemblance, session)),
        )
        .await
    }

    async fn rename_entity_in(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("rename_entity").await?;
        let request = RenameRequest {
            inputs: RenameInputs::current(),
            from: from.clone(),
            to: to.clone(),
            parent,
            day: date,
            token: resemblance.token.map(str::to_string),
            reason: resemblance.reason.map(str::to_string),
        };
        let events =
            match log.read(|state| prepare_rename(state, &state.declared_types(), &request))? {
                Ok(events) => events,
                Err(Declined::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
                Err(Declined::Refused(error)) => return Err(error),
            };
        let object = events.iter().find_map(|event| match event {
            ClaimEvent::ObjectRevised { object, .. } => Some(object.clone()),
            _ => None,
        });
        let at = log.clock().now();
        let mut batch = log.begin(events, at, session)?;
        // The reason a rename was let through is kept as a claim, decided over the State
        // the rename staged: made from the thing as it stands and the reasons it holds.
        if let Some(reason) = resemblance.kept_reason() {
            let object = object.ok_or_else(|| {
                MemoryError::Store("a rename was admitted for a handle nothing holds".into())
            })?;
            let declared = batch.working.declared_types();
            let name = batch.working.entity(to).map(|entity| entity.name);
            let held = batch
                .working
                .fields_served(&object, &declared)
                .get(memory::guard::TOLD_APART_BY)
                .cloned();
            let name = name.ok_or_else(|| {
                MemoryError::Store("the renamed thing is not in the State".into())
            })?;
            let claim =
                memory::rename_reason::claim(to, &name, held.as_deref(), reason, date, session);
            let job = log.jobless_for(&claim);
            match Box::pin(batch.admit(&claim, &job)).await? {
                Ok(_) => {}
                Err(Declined::Blocked { .. }) => {
                    return Err(MemoryError::InvalidFact(
                        "the claim that keeps the reason was blocked".into(),
                    ));
                }
                Err(Declined::Refused(error)) => return Err(error),
            }
        }
        log.finish(&call, &batch, handle_landed(to)).await?;
        log.read(|state| entity_named(state, to.as_str()))?
            .map(Guarded::Written)
            .map_err(EntityRefusal::error)
    }

    /// **archive_entity, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::archive_entity_in`].
    pub async fn archive_entity(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        if self.runs_serially()? {
            let (me, id, reason) = (self.clone(), id.clone(), reason.to_string());
            let session = session.map(str::to_string);
            return self
                .counted_serially("archive_entity", async move {
                    me.archive_entity_in(&id, &reason, session.as_deref()).await
                })
                .await;
        }
        self.counted(
            "archive_entity",
            Box::pin(self.archive_entity_in(id, reason, session)),
        )
        .await
    }

    async fn archive_entity_in(
        &self,
        id: &EntityId,
        reason: &str,
        session: Option<&str>,
    ) -> Result<Entity, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("archive_entity").await?;
        memory::validate_write_subject_in(&log.kinds()?, id)?;
        let (reason, _) = mention::prepared_reason(log, Some(reason), false).await?;
        let reason = reason.unwrap_or_default();
        let at = log.clock().now();
        let request = ArchiveRequest {
            handle: id.to_string(),
            reason,
            actor: job::current_actor(),
        };
        let (handle, events) = log
            .read(|state| {
                prepare_archive(state, &request, at)
                    .map(|events| (handle_of_revision(state, &events), events))
            })?
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        log.commit(&call, events, at, session, handle_landed(&handle))
            .await?;
        let mut archived = log
            .read(|state| entity_named(state, handle.as_str()))?
            .map_err(EntityRefusal::error)?;
        if let Some(held) = archived.archived.as_mut() {
            held.reason = mention::rendered_reason_in(log, &held.reason).await?;
        }
        Ok(archived)
    }

    /// **restore_entity, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::restore_entity_in`].
    pub async fn restore_entity(
        &self,
        id: &EntityId,
        history: Option<&memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        if self.runs_serially()? {
            let (me, id, history) = (self.clone(), id.clone(), history.cloned());
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "restore_entity",
                    Box::pin(async move {
                        me.restore_entity_in(&id, history.as_ref(), session.as_deref())
                            .await
                    }),
                )
                .await;
        }
        self.counted(
            "restore_entity",
            Box::pin(self.restore_entity_in(id, history, session)),
        )
        .await
    }

    async fn restore_entity_in(
        &self,
        id: &EntityId,
        history: Option<&memory::restore_history::RestoreHistory>,
        session: Option<&str>,
    ) -> Result<(Entity, Archived, Option<Fact>), MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("restore_entity").await?;
        let kinds = log.kinds()?;
        memory::validate_write_subject_in(&kinds, id)?;
        let ((events, was), handle) = log
            .read(|state| {
                prepare_restore(state, id.as_str(), &job::current_actor()).map(|decided| {
                    let handle = handle_of_revision(state, &decided.0);
                    (decided, handle)
                })
            })?
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        let claim = history.map(|history| history.claim(&handle, &was, session));
        if let Some(claim) = &claim {
            memory::validate_new_fact_in(&kinds, claim)?;
        }
        let at = log.clock().now();
        let mut batch = log.begin(events, at, session)?;
        let made = match &claim {
            None => None,
            Some(claim) => {
                let job = log.jobless_for(claim);
                match Box::pin(batch.admit(claim, &job)).await? {
                    Ok(record) => Some(record),
                    Err(Declined::Blocked { attempted, .. }) => {
                        return Err(MemoryError::InvalidFact(format!(
                            "the claim that records the restore of {attempted} was blocked"
                        )));
                    }
                    Err(Declined::Refused(error)) => return Err(error),
                }
            }
        };
        let fact = made.as_ref().map(|record| batch.fact(record)).transpose()?;
        // What the restore cleared is part of what it returned, because the claim that
        // records the restore needs it and a repeat of the call is answered with it.
        let mut landed = format!(
            "{{\"handle\":{},\"archived_at\":{},\"archived_reason\":{}",
            crate::request::json_text(handle.as_str()),
            crate::request::json_text(&was.at.to_string()),
            crate::request::json_text(&was.reason),
        );
        if let Some(fact) = &fact {
            landed.push_str(&format!(
                ",\"address\":{}",
                crate::request::json_text(&fact.address().to_string())
            ));
        }
        landed.push('}');
        log.finish(&call, &batch, landed).await?;
        let entity = log
            .read(|state| entity_named(state, handle.as_str()))?
            .map_err(EntityRefusal::error)?;
        let was = Archived {
            reason: mention::rendered_reason_in(log, &was.reason).await?,
            ..was
        };
        Ok((entity, was, fact))
    }

    /// **merge, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::merge_in`].
    pub async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        if self.runs_serially()? {
            let (me, folded, survivor, caller) = (
                self.clone(),
                folded.clone(),
                survivor.clone(),
                caller.clone(),
            );
            let reason = reason.map(str::to_string);
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "merge",
                    Box::pin(async move {
                        me.merge_in(
                            &folded,
                            &survivor,
                            reason.as_deref(),
                            date,
                            &caller,
                            session.as_deref(),
                        )
                        .await
                    }),
                )
                .await;
        }
        self.counted(
            "merge",
            Box::pin(self.merge_in(folded, survivor, reason, date, caller, session)),
        )
        .await
    }

    /// **A merge decided over the claims State and committed as one append through
    /// the log port.** The account of the fold, the places of what it moves and the
    /// event that says who was folded into whom are one batch. The receipt names the
    /// survivor and the account as the State holds them after the commit, and how many
    /// claims the plan moved from the duplicate.
    async fn merge_in(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("merge").await?;
        // The reason is text a reader meets: a mention in it is stored as a mark and one that
        // names nothing is refused before anything is written, as a claim's words are.
        let (reason, _) = Box::pin(mention::prepared_reason(log, reason, true)).await?;
        // The runs behind the duplicate's claims, so a thought another bot's run wrote
        // takes no seat in the survivor's room.
        let asked = log.read(|state| state.first_runs_on(folded.as_str()))?;
        let runs = match (&log.run_bots, asked.is_empty()) {
            (Some(run_bots), false) => run_bots(asked.into_iter().collect()).await?,
            _ => Default::default(),
        };
        let request = MergeRequest {
            folded: folded.clone(),
            survivor: survivor.clone(),
            reason,
            day: date,
            caller: caller.clone(),
            runs,
        };
        let at = log.clock().now();
        let (plan, events) = log.read(|state| {
            let plan =
                prepare_merge(state, &state.declared_types(), &request).map_err(|declined| {
                    match declined {
                        Declined::Refused(refused) => refused,
                        blocked => MemoryError::Store(format!(
                            "a merge was blocked, which no merge is: {blocked:?}"
                        )),
                    }
                })?;
            let staged = super::merge_staged_events(state, &plan, &request, at)?;
            // The bot that made the fold is the event's actor, filed under the id it
            // is stored by, as every claim write names its bot.
            let actor = state.resolve(caller.as_str()).map_or_else(
                || caller.clone(),
                |object| EntityId(state.survivor(object).0.clone()),
            );
            let origin = super::emit::Origin {
                actor: Some(crate::actor::Actor::Bot(actor)),
                run: session.map(str::to_string),
                written_at: Some(at),
            };
            let merged = super::emit::merge(
                plan.folded.clone(),
                plan.survivor.clone(),
                plan.records.clone(),
                plan.writes.clone(),
                &origin,
            );
            let mut events: Vec<_> = staged
                .into_iter()
                .map(|payload| {
                    let mut event = live(payload, at, origin.run.clone());
                    event.actor = origin.actor.clone();
                    event
                })
                .collect();
            events.push(merged);
            Ok::<_, MemoryError>((plan, events))
        })??;
        // The id of the call is spent in the batch of the merge, as a merge's receipt
        // always said who was folded into whom.
        let receipt = crate::request::take().map(|reservation| {
            (
                reservation,
                format!(
                    "{{\"folded\":{},\"survivor\":{}}}",
                    crate::request::json_text(&folded.to_string()),
                    crate::request::json_text(&survivor.to_string())
                ),
            )
        });
        // The key the folded role is filed under is taken before the append: a read that
        // fails after it would answer an error for a merge that landed.
        let folded_key = match memory::role_named_by(folded).is_some() {
            true => Some(log.read(|state| patch_write::storage_key_in(state, &plan.folded))?),
            false => None,
        };
        // **The receipt is made before the append**, from a copy of the State with the merge
        // applied, as a creation's is: a read that fails after the commit would answer an
        // error for a merge that landed, and a retry would be refused as already merged.
        let account = super::import::record_id(&plan.survivor, &plan.account.0);
        let (mut survived, mut record) = {
            let mut staged = log.read(Clone::clone)?;
            for event in &events {
                let _ = staged.apply(event);
            }
            let handle = staged.handle(&plan.survivor);
            handle
                .and_then(|handle| Some((staged.entity(&handle)?, staged.fact(&account)?)))
                .ok_or_else(|| {
                    MemoryError::Store("the merge's survivor and account are not held".to_string())
                })?
        };
        log.port
            .submit(receipt, Vec::new(), events.clone(), at)
            .await?;
        // The batch has landed. A claim of a seat it writes clears the home of that role,
        // and so does the fold of a role, whose renewal the survivor does not keep.
        log.kept(&events, None).await;
        if let (Some(key), Some(home)) = (&folded_key, &log.lease_home) {
            let _ = home.clear(key).await;
        }
        log.landed(&call, &events).await;
        // **Best effort from here**: the State as it stands after the commit refines the
        // receipt when it answers, and the receipt staged above stands when it does not.
        if let Ok(Some((served, held))) = log.read(|state| {
            let handle = state.handle(&plan.survivor)?;
            Some((state.entity(&handle)?, state.fact(&account)?))
        }) {
            (survived, record) = (served, held);
        }
        let _ = Box::pin(mention::rendered_fact_after(log, &mut record)).await;
        Ok(Merge {
            survivor: survived,
            folded: folded.clone(),
            record,
            rehomed: plan.moves.len(),
        })
    }

    /// **set_prose, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::set_prose_in`].
    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        if self.runs_serially()? {
            let (me, entity, prose) = (self.clone(), entity.clone(), prose.to_string());
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "set_prose",
                    Box::pin(
                        async move { me.set_prose_in(&entity, &prose, session.as_deref()).await },
                    ),
                )
                .await;
        }
        self.counted(
            "set_prose",
            Box::pin(self.set_prose_in(entity, prose, session)),
        )
        .await
    }

    /// **A page replaced, decided over the claims State and committed as one append
    /// through the log port.**
    async fn set_prose_in(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("set_prose").await?;
        memory::validate_write_subject_in(&log.kinds()?, entity)?;
        let (text, known) = Box::pin(mention::resolved_page(log, prose)).await?;
        let request = ProseRequest {
            handle: entity.to_string(),
            prose: text,
            actor: job::current_actor(),
        };
        let (events, stored, handle) = log
            .read(|state| {
                prepare_set_prose(state, &request).map(|(events, stored)| {
                    // The handle the page was written under: the receipt keeps it.
                    let handle = events.iter().find_map(|event| match event {
                        super::ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
                        _ => None,
                    });
                    (events, stored, handle)
                })
            })?
            .map_err(EntityRefusal::error)?;
        let handle = handle.ok_or_else(|| MemoryError::Store("no handle".to_string()))?;
        let at = log.clock().now();
        let events: Vec<Event<ClaimEvent>> = events
            .into_iter()
            .map(|payload| live(payload, at, session.map(str::to_string)))
            .collect();
        // The id of the call is spent in the batch of the write, once the write is
        // decided: a refusal before this point leaves the id unspent.
        let receipt = crate::request::take().map(|reservation| {
            (
                reservation,
                format!(
                    "{{\"handle\":{}}}",
                    crate::request::json_text(handle.as_str())
                ),
            )
        });
        log.port
            .submit(receipt, Vec::new(), events.clone(), at)
            .await?;
        log.after_the_append(&call, &events, None).await;
        Ok(mention::rendered(&known.kinds, &stored, &known))
    }

    // ── claims ────────────────────────────────────────────────────────────

    /// **capture, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::capture_in`].
    pub async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            return self
                .counted_serially(
                    "capture",
                    Box::pin(async move { me.capture_in(fact).await }),
                )
                .await;
        }
        self.counted("capture", Box::pin(self.capture_in(fact)))
            .await
    }

    /// **A claim captured, decided over the claims State and committed as one append
    /// through the log port.** A call that carries no job is decided under the job of
    /// its claim.
    /// **An edit of a record the build supplies, decided over the State.** `None` when the
    /// handle is no supplied record, and the caller edits it as any stored thing. The
    /// operator's name and aliases are one claim's settings on the record (rule 508): the claim
    /// is the edit's own, with the settings laid on it when the call carries one. An edit that
    /// names no label is that claim alone, and the record is answered as the State lists it.
    async fn overlay_write(
        &self,
        log: &LogPath,
        handle: &EntityId,
        patch: &EntityPatch,
        claim: Option<NewFact>,
    ) -> Result<Option<Guarded<(Entity, Option<Fact>)>>, MemoryError> {
        // An edit that names no label of a supplied record is its claim alone.
        if !patch.edits_a_label()
            && let Some(claim) = claim.clone()
            && log.read(|state| is_supplied_handle(state, handle.as_str()))?
        {
            let entity = log
                .read(|state| entity_named(state, handle.as_str()))?
                .map_err(EntityRefusal::error)?;
            return Ok(Some(match self.capture_in_as(claim, true).await? {
                Guarded::Written(fact) => Guarded::Written((entity, Some(fact))),
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
            }));
        }
        let edit = match log.read(|state| prepare_overlay_edit(state, handle.as_str(), patch))? {
            Ok(None) => return Ok(None),
            Ok(Some(edit)) => edit,
            Err(EntityRefusal::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Some(Guarded::Blocked {
                    attempted: EntityId(attempted),
                    candidates,
                }));
            }
            Err(refused) => return Err(refused.error()),
        };
        let carried = claim.is_some();
        let mut claim = claim.unwrap_or_else(|| {
            let mut fact = NewFact::about(
                handle.clone(),
                format!("Set the {} of this record.", edit.what),
                log.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            fact.session = patch.session.clone();
            fact
        });
        claim.sets.extend(edit.fields.keys().cloned());
        claim.fields.extend(edit.fields);
        Ok(Some(match self.capture_in_as(claim, true).await? {
            Guarded::Written(fact) => Guarded::Written((edit.after, carried.then_some(fact))),
            Guarded::Blocked {
                attempted,
                candidates,
            } => Guarded::Blocked {
                attempted,
                candidates,
            },
        }))
    }

    /// Check a capture through the same admission as a write, without appending it.
    pub async fn check_capture(&self, fact: NewFact) -> Result<Guarded<()>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        Ok(
            match self
                .admit_capture(log, fact, false, log.clock().now())
                .await?
            {
                Guarded::Written(_) => Guarded::Written(()),
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
            },
        )
    }

    async fn admit_capture(
        &self,
        log: &LogPath,
        fact: NewFact,
        overlay_allowed: bool,
        at: jiff::Timestamp,
    ) -> Result<Guarded<super::capture_write::Admission>, MemoryError> {
        if !overlay_allowed {
            memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        }
        log.refused_by_the_case(&fact)?;
        memory::validate_new_fact_in(&log.kinds()?, &fact)?;
        let (fact, _) = match Box::pin(mention::prepare_fact(log, fact)).await? {
            Guarded::Written(prepared) => prepared,
            Guarded::Blocked {
                attempted,
                candidates,
            } => {
                return Ok(Guarded::Blocked {
                    attempted,
                    candidates,
                });
            }
        };
        let job = job::current().unwrap_or_else(|| log.jobless_for(&fact));
        let admitted = match admit_fact(&Lent(log.port.as_ref()), &fact, &job, at).await? {
            Ok(admitted) => admitted,
            Err(Declined::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(Guarded::Blocked {
                    attempted,
                    candidates,
                });
            }
            Err(Declined::Refused(error)) => return Err(error),
        };
        // Ordered admission owns the source and reference refusals. A newer
        // heartbeat can still refuse this candidate before anything commits.
        if let Some(home) = &log.lease_home {
            super::lease_home::check_claim(
                home.as_ref(),
                &Lent(log.port.as_ref()),
                &fact.subject,
                &fact.fields,
            )
            .await?;
        }
        Ok(Guarded::Written(admitted))
    }

    async fn capture_in(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.capture_in_as(fact, false).await
    }

    /// **The body of a capture.** The keys that carry the operator's name are refused to a
    /// caller; the edit of a supplied record writes them, and says so.
    async fn capture_in_as(
        &self,
        fact: NewFact,
        overlay_allowed: bool,
    ) -> Result<Guarded<Fact>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        // Boxed: the decision's future is large, and every caller of the verb holds it.
        Box::pin(async move {
            let call = log.entered("capture").await?;
            let at = log.clock().now();
            let admitted = match self.admit_capture(log, fact, overlay_allowed, at).await? {
                Guarded::Written(admitted) => admitted,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
            };
            // The id of the call is spent in the batch of the write, once the write is
            // decided: a refusal or a block before this point leaves the id unspent.
            let address = log.read(|state| {
                admitted
                    .events
                    .iter()
                    .find_map(|event| match &event.payload {
                        super::ClaimEvent::RecordCreated { claim, .. } => state
                            .handle(&claim.home)
                            .map(|home| format!("{home}#{}", claim.label)),
                        _ => None,
                    })
            })?;
            let receipt = crate::request::take().map(|reservation| {
                let landed = address
                    .as_deref()
                    .map_or_else(|| "null".to_string(), crate::request::json_text);
                (reservation, format!("{{\"address\":{landed}}}"))
            });
            log.port
                .submit(receipt, Vec::new(), admitted.events.clone(), at)
                .await?;
            log.after_the_append(&call, &admitted.events, None).await;
            let mut stored = log
                .read(|state| state.fact(&admitted.record))?
                .ok_or_else(|| MemoryError::Store("an admitted capture is not held".into()))?;
            mention::rendered_fact_after(log, &mut stored).await?;
            Ok(Guarded::Written(stored))
        })
        .await
    }

    /// **capture_many, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::capture_many_in`].
    pub async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            return self
                .counted_serially(
                    "capture_many",
                    Box::pin(async move { me.capture_many_in(facts, continuation_of).await }),
                )
                .await;
        }
        self.counted(
            "capture_many",
            Box::pin(self.capture_many_in(facts, continuation_of)),
        )
        .await
    }

    /// **A group of claims captured in one append.** Each is decided over the State
    /// with the events of the claims before it applied, so a continuation finds its
    /// heading and a size rule sees the claims already staged; a refusal or a block of
    /// any one commits none.
    async fn capture_many_in(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        for fact in &facts {
            memory::owned::refuse_overlay_keys(fact.fields.keys())?;
        }
        let job = job::current()
            .ok_or_else(|| MemoryError::Store("a capture group has no admission job".into()))?;
        let call = log.entered("capture_many").await?;
        for fact in &facts {
            log.refused_by_the_case(fact)?;
        }
        let kinds = log.kinds()?;
        let at = log.clock().now();
        let mut working = log.read(Clone::clone)?;
        let mut written: Vec<Fact> = Vec::with_capacity(facts.len());
        let mut events = Vec::new();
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
            memory::validate_new_fact_in(&kinds, &fact)?;
            let (fact, _) = match Box::pin(mention::prepare_fact(log, fact)).await? {
                Guarded::Written(prepared) => prepared,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
            };
            let admitted = match Box::pin(admit_fact(&working, &fact, &job, at)).await? {
                Ok(admitted) => admitted,
                Err(Declined::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
                Err(Declined::Refused(error)) => return Err(error),
            };
            if let Some(home) = &log.lease_home {
                super::lease_home::check_claim(
                    home.as_ref(),
                    &working,
                    &fact.subject,
                    &fact.fields,
                )
                .await?;
            }
            for event in &admitted.events {
                let _ = working.apply(event);
            }
            let stored = working
                .fact(&admitted.record)
                .ok_or_else(|| MemoryError::Store("an admitted capture is not held".into()))?;
            written.push(stored);
            events.extend(admitted.events);
        }
        if !events.is_empty() {
            let receipt = crate::request::take().map(|reservation| {
                let addresses: Vec<String> = written
                    .iter()
                    .map(|fact| crate::request::json_text(&fact.address().to_string()))
                    .collect();
                (
                    reservation,
                    format!("{{\"addresses\":[{}]}}", addresses.join(",")),
                )
            });
            log.port
                .submit(receipt, Vec::new(), events.clone(), at)
                .await?;
            log.after_the_append(&call, &events, None).await;
        }
        Box::pin(mention::rendered_facts_in(log, &mut written)).await?;
        Ok(Guarded::Written(written))
    }

    /// **update_fact, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::update_fact_in`].
    pub async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        if self.runs_serially()? {
            let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
            return self
                .counted_serially(
                    "update_fact",
                    Box::pin(async move { me.update_fact_in(&address, patch, &caller).await }),
                )
                .await;
        }
        self.counted(
            "update_fact",
            Box::pin(self.update_fact_in(address, patch, caller)),
        )
        .await
    }

    /// **A claim edited, decided over the claims State and committed as one append
    /// through the log port.** The bot each run belongs to is asked of the run lookup
    /// the handle holds, and what the rules of the declared types found besides a
    /// refusal goes to the reporter it holds.
    ///
    /// **A role's lease** is read from the State, which lays the last renewal over the
    /// claim; a renewal that appends nothing is kept in the heartbeat home in place, and
    /// a write that landed and moved a lease tells the home afterwards ([`after_append`]).
    async fn update_fact_in(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        memory::owned::refuse_overlay_keys_in_patch(&patch)?;
        // Boxed: the decision's future is large, and every caller of the verb holds it.
        Box::pin(async move {
            let call = log.entered("update_fact").await?;
            if let Some(home) = &log.lease_home
                && let Some(renewed) =
                    renew_in_place(home.as_ref(), &Lent(log.port.as_ref()), address, &patch).await?
            {
                // The renewal appended nothing: the batch has no events to read the thing
                // from, so it names the role, which is what the layers re-read.
                log.told(&call, vec![renewed.home.clone()], false).await;
                return Ok(Guarded::Written(renewed));
            }
            let (patch, _) = match Box::pin(mention::prepare_edit(log, address, patch)).await? {
                Guarded::Written(prepared) => prepared,
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
            };
            let renewal = renewal_moment(&patch);
            let at = log.clock().now();
            let mut asked = log.read(|state| state.first_runs_on(address.home.as_str()))?;
            asked.extend(patch.session.clone().map(crate::log::RunId));
            let runs = match (&log.run_bots, asked.is_empty()) {
                (Some(run_bots), false) => run_bots(asked.into_iter().collect()).await?,
                _ => Default::default(),
            };
            let heartbeat_fields = (patch.role_move.is_none()
                && memory::role_named_by(&address.home).is_some())
            .then(|| patch.fields.clone());
            let request = patch_write::request_of(
                address,
                patch,
                caller,
                runs,
                log.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            let patched = match patch_write::admit_patch(&Lent(log.port.as_ref()), request, at)? {
                Ok(patched) => patched,
                Err(Declined::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(Guarded::Blocked {
                        attempted,
                        candidates,
                    });
                }
                Err(Declined::Refused(error)) => return Err(error),
            };
            if let (Some(home), Some(fields)) = (&log.lease_home, &heartbeat_fields) {
                super::lease_home::check_claim(
                    home.as_ref(),
                    &Lent(log.port.as_ref()),
                    &address.home,
                    fields,
                )
                .await?;
            }
            if let Some(report) = &log.must_reporter {
                report(patched.verdict);
            }
            // The id of the call is spent in the batch of the write, once the write is
            // decided: a refusal or a block before this point leaves the id unspent.
            let landed =
                log.read(|state| patch_write::landed_of(state, address, &patched.edited))?;
            let receipt = crate::request::take().map(|reservation| (reservation, landed));
            log.port
                .submit(receipt, Vec::new(), patched.staged.events.clone(), at)
                .await?;
            log.after_the_append(&call, &patched.staged.events, renewal.as_deref())
                .await;
            let mut stored = log
                .read(|state| state.fact(&patched.edited))?
                .ok_or_else(|| {
                    MemoryError::Store("the edit committed and its claim is not held".to_string())
                })?;
            Box::pin(mention::rendered_fact_after(log, &mut stored)).await?;
            Ok(Guarded::Written(stored))
        })
        .await
    }

    /// **retract, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::retract_in`].
    pub async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        if self.runs_serially()? {
            let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
            let reason = reason.map(str::to_string);
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "retract",
                    Box::pin(async move {
                        me.retract_in(
                            &address,
                            reason.as_deref(),
                            date,
                            &caller,
                            session.as_deref(),
                        )
                        .await
                    }),
                )
                .await;
        }
        self.counted(
            "retract",
            Box::pin(self.retract_in(address, reason, date, caller, session)),
        )
        .await
    }

    /// **A retraction**: the claim archived and a dated account written beside it, as
    /// one append through the log port.
    async fn retract_in(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        match log
            .retract(address, reason, date, caller, session, None)
            .await?
        {
            Guarded::Written((taken_back, _)) => Ok(taken_back),
            Guarded::Blocked { .. } => Err(MemoryError::Store(
                "a retraction with no companion claim was blocked".to_string(),
            )),
        }
    }

    /// **retract_with_claim, entered through the writer's queue when the handle holds one**; the body is
    /// [`Self::retract_with_claim_in`].
    pub async fn retract_with_claim(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        if self.runs_serially()? {
            let (me, address, caller) = (self.clone(), address.clone(), caller.clone());
            let reason = reason.map(str::to_string);
            let session = session.map(str::to_string);
            return self
                .counted_serially(
                    "retract_with_claim",
                    Box::pin(async move {
                        me.retract_with_claim_in(
                            &address,
                            reason.as_deref(),
                            date,
                            &caller,
                            session.as_deref(),
                            claim,
                        )
                        .await
                    }),
                )
                .await;
        }
        self.counted(
            "retract_with_claim",
            Box::pin(self.retract_with_claim_in(address, reason, date, caller, session, claim)),
        )
        .await
    }

    /// **The retraction and its companion claim as one append.** A refusal or a block
    /// of the claim returns before the commit, so the retraction is never stored
    /// without it.
    async fn retract_with_claim_in(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
        claim: NewFact,
    ) -> Result<Guarded<(Retraction, Fact)>, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        Ok(
            match log
                .retract(address, reason, date, caller, session, Some(claim))
                .await?
            {
                Guarded::Written((taken_back, Some(claimed))) => {
                    Guarded::Written((taken_back, claimed))
                }
                Guarded::Written(_) => {
                    return Err(MemoryError::Store(
                        "the act committed and its claim is not held".to_string(),
                    ));
                }
                Guarded::Blocked {
                    attempted,
                    candidates,
                } => Guarded::Blocked {
                    attempted,
                    candidates,
                },
            },
        )
    }

    // ── the app's events and the declarations ─────────────────────────────

    /// **record_app_event, entered through the writer's queue when the handle holds one**; the
    /// body is [`Self::record_app_event_in`].
    pub async fn record_app_event(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            return self
                .counted_serially(
                    "record_app_event",
                    Box::pin(async move { me.record_app_event_in(event).await }),
                )
                .await;
        }
        self.counted(
            "record_app_event",
            Box::pin(self.record_app_event_in(event)),
        )
        .await
    }

    /// **An app's event, its first claim and the spent attempt, decided over the claims
    /// State and the ledger and committed as one append.** A race for one attempt is
    /// settled by the log: a write the log moved under answers a conflict and is decided
    /// again over what the log holds now, and the winner's attempt is then answered as a
    /// repeat. The server composed the words of the event from values that cannot spell a
    /// handle, so nothing is resolved on the way in.
    async fn record_app_event_in(
        &self,
        event: crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        memory::owned::refuse_overlay_keys(event.first.fields.keys())?;
        if event.first.subject != event.entity.id {
            return Err(MemoryError::InvalidFact(format!(
                "the first claim is about {}, and the thing being made is {}",
                event.first.subject, event.entity.id
            )));
        }
        log.port.settle().await?;
        memory::validate_new_fact_in(&log.kinds()?, &event.first)?;
        for _ in 0..APP_ATTEMPTS {
            match Box::pin(self.record_app_event_once(log, &event)).await {
                Err(MemoryError::Conflict) => continue,
                landed => return landed,
            }
        }
        Err(MemoryError::Conflict)
    }

    /// **One pass of [`Self::record_app_event_in`]**: the attempt's row decides before
    /// anything is written, and is written in the batch of the event it records.
    async fn record_app_event_once(
        &self,
        log: &LogPath,
        event: &crate::app::AppEvent,
    ) -> Result<crate::app::AppOutcome, MemoryError> {
        use crate::app::{AppOutcome, AppReceipt};
        use crate::request::events::{AppAttempt, AppKey, LedgerEvent};
        let call = log.entered("record_app_event").await?;
        let key = AppKey {
            app_id: event.app.clone(),
            event_key: event.attempt.clone(),
        };
        if let Some((digest, receipt)) = log.port.app_attempt(&key)? {
            return Ok(if digest != event.digest {
                AppOutcome::Conflict
            } else {
                AppOutcome::Repeat(receipt)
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
        let new_key = log.free_key()?;
        let (events, entity) =
            match log.read(|state| prepare_add_entity(state, &event.entity, &new_key))? {
                Ok(decided) => decided,
                Err(EntityRefusal::Blocked {
                    attempted,
                    candidates,
                }) => {
                    return Ok(AppOutcome::Landed(Box::new(Guarded::Blocked {
                        attempted: EntityId(attempted),
                        candidates,
                    })));
                }
                Err(refused) => return Err(refused.error()),
            };
        let at = log.clock().now();
        let mut batch = log.begin(events, at, event.entity.session.as_deref())?;
        let record = match Box::pin(batch.admit(&event.first, &job)).await? {
            Ok(record) => record,
            Err(Declined::Blocked {
                attempted,
                candidates,
            }) => {
                return Ok(AppOutcome::Landed(Box::new(Guarded::Blocked {
                    attempted,
                    candidates,
                })));
            }
            Err(Declined::Refused(error)) => return Err(error),
        };
        let mut fact = batch.fact(&record)?;
        let receipt = AppReceipt {
            handle: entity.id.to_string(),
            address: fact.address().to_string(),
        };
        let landed = format!(
            "{{\"handle\":{},\"address\":{}}}",
            crate::request::json_text(&receipt.handle),
            crate::request::json_text(&receipt.address),
        );
        let attempt = LedgerEvent::AppAttemptCommitted(AppAttempt {
            key,
            digest: event.digest.clone(),
            landed,
            written_at: at,
        });
        log.port
            .submit(None, vec![attempt], batch.events.clone(), at)
            .await?;
        log.landed(&call, &batch.events).await;
        Box::pin(mention::rendered_facts_in(
            log,
            std::slice::from_mut(&mut fact),
        ))
        .await?;
        Ok(AppOutcome::Landed(Box::new(Guarded::Written((
            entity, fact,
        )))))
    }

    /// **declare_type, entered through the writer's queue when the handle holds one**; the
    /// body is [`Self::declare_type_in`].
    pub async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError> {
        self.declare_type_job(declared, by_session, None)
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
        self.declare_type_job(declared, by_session, Some(FoldOverride { token, reason }))
            .await
    }

    async fn declare_type_job(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
        override_words: Option<FoldOverride>,
    ) -> Result<TypeDeclaration, MemoryError> {
        if self.runs_serially()? {
            let me = self.clone();
            let session = by_session.map(str::to_string);
            return self
                .counted_serially(
                    "declare_type",
                    Box::pin(async move {
                        me.declare_type_in(declared, session.as_deref(), override_words)
                            .await
                    }),
                )
                .await;
        }
        self.counted(
            "declare_type",
            Box::pin(self.declare_type_in(declared, by_session, override_words)),
        )
        .await
    }

    /// **A declaration decided over the claims State and committed as one append**: the
    /// event that declares it, with the id of the call spent in the batch. A declaration
    /// the State already holds appends nothing and answers as landed.
    async fn declare_type_in(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
        override_words: Option<FoldOverride>,
    ) -> Result<TypeDeclaration, MemoryError> {
        let Some(log) = &self.log else {
            return Err(no_log());
        };
        let call = log.entered("declare_type").await?;
        let at = log.clock().now();
        let kinds = log.kinds()?;
        // Validate before the override; shipped and numbering refusals follow it.
        let declared = if override_words.is_some() {
            types::validate_type_in(&kinds, &declared)?;
            declared.normalized()
        } else {
            declared
        };
        let moved = if let Some(FoldOverride { token, reason }) = &override_words {
            let moved =
                log.read(|state| super::type_change::fold_moves_on_held_keys(state, &declared))?;
            if !moved.is_empty() {
                let expected = super::type_change::fold_move_token(&declared, &moved);
                if token.as_deref() != Some(expected.as_str())
                    || memory::guard::kept_override_reason(token.as_deref(), reason.as_deref())
                        .is_none()
                {
                    return Err(MemoryError::RefusalForFoldMoves {
                        incoming: Box::new(declared),
                        moved,
                        token: expected,
                        reason_owed: token.is_some()
                            && reason
                                .as_deref()
                                .is_none_or(|reason| reason.trim().is_empty()),
                    });
                }
            }
            moved
        } else {
            Vec::new()
        };
        let (declared, events) = log.read(|state| {
            super::type_change::prepare_declare_type(
                state,
                &declared,
                &kinds,
                at,
                by_session.map(str::to_string),
            )
        })??;
        let landed = format!("{{\"name\":{}}}", crate::request::json_text(&declared.name));
        let receipt = crate::request::take().map(|reservation| (reservation, landed));
        // A declaration the State holds makes no event: with no id to spend there is
        // nothing to append, and the call answers as landed.
        if events.is_empty() && receipt.is_none() {
            return Ok(TypeDeclaration { declared, moved });
        }
        log.port
            .submit(receipt, Vec::new(), events.clone(), at)
            .await?;
        log.landed(&call, &events).await;
        Ok(TypeDeclaration { declared, moved })
    }
}

/// The answer of a verb on a handle that holds no log, which no constructor makes.
fn no_log() -> MemoryError {
    MemoryError::Store("this write handle holds no log".into())
}
