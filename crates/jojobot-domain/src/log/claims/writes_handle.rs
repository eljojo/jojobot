//! **The memory writes, through one handle.**
//!
//! A [`Writes`] is the twin of [`Reads`](super::Reads): a concrete, cheaply cloned handle on the
//! claims' door to the log. **Every verb is one decision over one [`Turn`]**, run in the writer's
//! queue and saved as one append with the id of the call. A refusal leaves a decision by `?` as a
//! [`MemoryError`]; a block is an answer, so [`answered`] makes it one.

use std::future::Future;
use std::sync::Arc;

use jiff::{Timestamp, civil::Date};

use super::after_append::touched_by;
use super::capture_write::{Lent, jobless_actor, jobless_job};
use super::entity_write::{ProseRequest, prepare_set_prose};
use super::import::live;
use super::lease_home::{LeaseHome, after_append, check_claim, renew_in_place, storage_key_in};
use super::turn::{Change, Draw, Turn, fits_an_answer};
use super::type_change::{self, FoldOverride, TypeDeclaration};
use super::{
    ClaimEvent, MergeRequest, Reads, RenameRequest, State, job, prepare_merge, prepare_rename,
};
use crate::actor::Actor;
use crate::app::{AppEvent, AppOutcome};
use crate::clock::Clock;
use crate::log::command::{Log, Prepared};
use crate::log::mail::{MailEvent, Post};
use crate::log::projection::{FamilyPort, FamilyView, Member};
use crate::log::watch::{End, Landed, Operation, Rail, Watched};
use crate::log::{Event, RunId};
use crate::mailbox::MailboxError;
use crate::memory::{
    self as memory, Entity, EntityId, EntityKind, Fact, FactAddress, FactPatch, Guarded,
    MemoryError, Merge, NewEntity, NewFact, Retraction, mention, types,
};
use crate::request::events::{AppAttempt, AppKey, Commit, LedgerEvent, RequestKey};
use crate::request::{Request, RequestId, json_text};
use crate::session::role_write::RoleWrite;
use crate::session::{ROLE_HOLDER, renewal_is_due, role_state};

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
    draw: Draw,
    pushes: bool,
    /// **Work a case runs before each verb enters the writer's queue.** Compiled with the
    /// `testing` feature alone, so a served build has neither the field nor the check.
    #[cfg(feature = "testing")]
    before: Option<BeforeWrite>,
}

#[cfg(any(test, feature = "testing"))]
mod testing;
#[cfg(any(test, feature = "testing"))]
pub use testing::tried;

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

/// What a write of the memory is refused with, by the rules here or by its caller's own.
pub trait Refuses: From<MemoryError> + Send + 'static {
    /// What a call that can answer this wrote, for who counts the writes.
    const RAIL: Rail = Rail::Memory;

    /// How a call that answered this ended, as [`End`] tells it of the log's own errors.
    fn end(&self) -> End {
        End::Refused
    }
}

impl Refuses for MemoryError {
    fn end(&self) -> End {
        match self {
            Self::Store(_) | Self::Indeterminate | Self::Conflict => End::StoreError,
            // A block is an answer.
            Self::Blocked { .. } => End::Ok,
            _ => End::Refused,
        }
    }
}

impl Refuses for MailboxError {
    const RAIL: Rail = Rail::Mailboxes;

    fn end(&self) -> End {
        match self {
            Self::Store(_) | Self::Indeterminate | Self::Conflict => End::StoreError,
            _ => End::Refused,
        }
    }
}

/// The handle the object an admitted decision revised wears now.
pub(in crate::log::claims) fn handle_of_revision(
    state: &State,
    events: &[ClaimEvent],
) -> Result<EntityId, MemoryError> {
    events
        .iter()
        .find_map(|event| match event {
            ClaimEvent::ObjectRevised { object, .. } => state.handle(object),
            _ => None,
        })
        .ok_or_else(|| MemoryError::Store("no handle".to_string()))
}

/// The steps of a write, which each verb takes in this order.
impl Writes {
    /// **Run one verb in the writer's queue**, and tell the watchers how long the caller
    /// waited and how the call ended. The work is boxed here, so the caller's future holds a
    /// pointer to it.
    fn run<T: Send + 'static, E: Refuses>(
        &self,
        rail: Rail,
        operation: Operation,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> impl Future<Output = Result<T, E>> + Send {
        let work = Box::pin(work);
        async move {
            self.log.has_its_writer().map_err(MemoryError::from)?;
            #[cfg(feature = "testing")]
            if let Some(before) = &self.before {
                before().await;
            }
            let began = std::time::Instant::now();
            let answer = self.log.serially(work).await;
            let end = answer.as_ref().map_or_else(E::end, |_| End::Ok);
            self.log.watched.ended(Some(rail), operation, end, began);
            answer
        }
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
            pushes: false,
            #[cfg(feature = "testing")]
            before: None,
        }
    }

    /// The same handle, stamping with `clock`.
    pub fn on_clock(self, clock: Clock) -> Writes {
        Writes { clock, ..self }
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

    /// This handle, where a person is told of new mail by a push.
    pub fn pushing(self) -> Writes {
        Writes {
            pushes: true,
            ..self
        }
    }

    /// This handle with another source of keys for new things.
    pub fn drawing(mut self, draw: Draw) -> Writes {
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

/// **One change, decided and saved.** Every verb below is this with a decision in it.
impl Writes {
    /// **Decide one change and save it.** `decide` runs in the writer over one [`Turn`], and
    /// answers with what its caller is told and what a repeat of the request is told. A refusal
    /// saves nothing, and so does a decision that changes nothing.
    pub async fn decide<T: Send + 'static, E: Refuses>(
        &self,
        by: Actor,
        run: Option<String>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), E> + Send + 'static,
    ) -> Result<T, E> {
        let me = self.clone();
        self.run(E::RAIL, Operation::Write, async move {
            me.log.port.settle().await.map_err(MemoryError::from)?;
            me.decided(by, run, decide).await
        })
        .await
    }

    /// **Decide an act on mail and save it.** One that changes nothing is answered without the
    /// writer.
    pub async fn mail<T: Send + 'static>(
        &self,
        by: Actor,
        run: Option<String>,
        act: impl Fn(Post<'_>, Timestamp) -> Result<Prepared<MailEvent, T>, MailboxError>
        + Send
        + 'static,
    ) -> Result<T, MailboxError> {
        let (at, began) = (self.clock().now(), std::time::Instant::now());
        let looked = self.lent().families(|view| act(view.into(), at));
        let looked = looked.map_err(MailboxError::from).and_then(|looked| looked);
        if looked
            .as_ref()
            .is_ok_and(|looked| !looked.events.is_empty())
        {
            return self
                .decide(by, run, move |turn| Ok((turn.mail(act)?, String::new())))
                .await;
        }
        let end = looked.as_ref().map_or_else(MailboxError::end, |_| End::Ok);
        self.log
            .watched
            .ended(Some(Rail::Mailboxes), Operation::Write, end, began);
        looked.map(|looked| looked.answer)
    }

    /// The body of [`Self::decide`], for a caller that is in the writer's queue already.
    async fn decided<T, E: Refuses>(
        &self,
        by: Actor,
        run: Option<String>,
        decide: impl FnOnce(&mut Turn<'_>) -> Result<(T, String), E>,
    ) -> Result<T, E> {
        let at = self.clock().now();
        let job = job::current().unwrap_or_else(|| jobless_job(&by));
        let (answer, landed, change) = self.lent().families(|view| {
            let mut turn = Turn::new(
                view,
                by,
                run.map(RunId),
                at,
                job,
                self.draw.clone(),
                self.pushes,
            );
            let (answer, landed) = decide(&mut turn)?;
            turn.starts_still_fit()?;
            Ok::<_, E>((answer, landed, turn.change))
        })??;
        self.save(change, landed, at).await?;
        Ok(answer)
    }

    /// **Save a change and tell who follows the log, in the one order**: the leases it claims are
    /// asked of the heartbeat home, then the append with the id it spends, then the home, then the
    /// layers behind the log. The call has landed at the append, so no later step fails it.
    async fn save(&self, change: Change, landed: String, at: Timestamp) -> Result<(), MemoryError> {
        let lent = self.lent();
        if let Some(home) = &self.lease_home {
            for (role, fields) in &change.leases {
                check_claim(home.as_ref(), &lent, role, fields).await?;
            }
        }
        if change.events.is_empty() && change.beside.is_empty() && !change.spends_unchanged {
            return Ok(());
        }
        // The id is spent with the write: what writes nothing leaves it free.
        let call = crate::request::unspent();
        let spent = call
            .as_deref()
            .map(|call| self.spend(call.request(), landed, at))
            .transpose()?;
        let key = spent.as_ref().map(|commit| commit.request.key.clone());
        let spent = spent.map(|commit| Member::Ledger(LedgerEvent::RequestCommitted(commit)));
        let claims = change.events.iter().cloned().map(Member::Claims);
        let members = spent
            .into_iter()
            .chain(claims)
            .chain(change.beside)
            .collect::<Vec<_>>();
        if members.is_empty() {
            return Ok(());
        }
        self.log.port.submit(members, at).await?;
        if let (Some(call), Some(key)) = (call, key) {
            call.spend(key);
        }
        if let Some(home) = &self.lease_home {
            after_append(
                home.as_ref(),
                &lent,
                &change.events,
                change.renewal.as_deref(),
            )
            .await;
            if let Some(folded) = &change.folded_role {
                let _ = home.clear(folded).await;
            }
        }
        if let Ok(landed) = self.read(|state| touched_by(state, &change.events)) {
            self.log.watched.landed(&landed).await;
        }
        Ok(())
    }
}

/// The ids that calls carry.
impl Writes {
    /// The write that spends an id. One that is spent already belongs to a call that landed first,
    /// and this one is sent again to be told so.
    fn spend(
        &self,
        request: &Request,
        landed: String,
        at: Timestamp,
    ) -> Result<Commit, MemoryError> {
        self.lent().families(|view| {
            let bot = view.claims.wearer_of(request.bot.as_str()).cloned();
            let bot = bot.ok_or_else(|| {
                MemoryError::Refused("the bot of the request answers to nothing".into())
            })?;
            match view.ledger.lookup(&bot, &request.id, at) {
                Some(_) => Err(MemoryError::Conflict),
                None => Ok(Commit::of(request, bot, landed, at)),
            }
        })?
    }

    /// **What an id was spent on**, or none for one that is free. It waits its turn behind the
    /// writes, so a call sent again finds what the first one did.
    pub async fn spent(
        &self,
        bot: &EntityId,
        id: &RequestId,
    ) -> Result<Option<Commit>, MemoryError> {
        let (me, bot, id) = (self.clone(), bot.clone(), id.clone());
        self.run(Rail::Requests, Operation::Lookup, async move {
            me.log.port.settle().await?;
            let at = me.clock().now();
            let held = |view: FamilyView<'_>| {
                view.ledger
                    .lookup(view.claims.wearer_of(bot.as_str())?, &id, at)
                    .cloned()
            };
            me.lent().families(held)
        })
        .await
    }

    /// Keep what a call was answered, for when it is sent again.
    pub async fn keep_answer(&self, key: RequestKey, receipt: String) -> Result<(), MemoryError> {
        let me = self.clone();
        let kept = Member::Ledger(LedgerEvent::RequestReceiptRecorded { key, receipt });
        self.run(Rail::Requests, Operation::Fill, async move {
            me.log.port.settle().await?;
            Ok(me.log.port.submit(vec![kept], me.clock().now()).await?)
        })
        .await
    }
}

/// Who a write is made by: the job's actor, or the one its claim names.
fn by(claim: Option<&NewFact>) -> Actor {
    job::current()
        .map(|job| job.actor)
        .unwrap_or_else(|| match claim {
            Some(claim) => jobless_actor(claim),
            None => job::current_actor(),
        })
}

/// What a repeat of a call that wrote a thing, a claim or both is answered.
fn landed(handle: Option<&EntityId>, fact: Option<&Fact>) -> String {
    let handle = handle.map(|handle| ("handle", handle.to_string()));
    let address = fact.map(|fact| ("address", fact.address().to_string()));
    let said = |(key, value): (&str, String)| format!("\"{key}\":{}", json_text(&value));
    let said: Vec<_> = handle.into_iter().chain(address).map(said).collect();
    format!("{{{}}}", said.join(","))
}

/// The verbs on things.
impl Writes {
    /// **A thing made.**
    pub async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
        answered(self.made(new, None).await.map(|(entity, _)| entity))
    }

    /// **A thing made with its first claim**, and what is written with it, in one append.
    pub async fn add_entity_with_first_claim(
        &self,
        new: NewEntity,
        first: NewFact,
    ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
        let made = self.made(new, Some(first)).await;
        answered(made.map(|(entity, fact)| (entity, fact.expect("a claim was sent"))))
    }

    async fn made(
        &self,
        new: NewEntity,
        first: Option<NewFact>,
    ) -> Result<(Entity, Option<Fact>), MemoryError> {
        self.decide(by(first.as_ref()), new.session.clone(), move |turn| {
            if let Some(first) = first.as_ref().filter(|first| first.subject != new.id) {
                return Err(MemoryError::InvalidFact(format!(
                    "a claim written with a new thing is about {}, and the thing being made is {}",
                    first.subject, new.id
                )));
            }
            let entity = turn.make(&new)?;
            let record = first.map(|first| turn.first(first)).transpose()?;
            let fact = record.map(|record| turn.fact(&record)).transpose()?;
            let landed = landed(Some(&entity.id), fact.as_ref());
            Ok(((entity, fact), landed))
        })
        .await
    }

    /// **A handle renamed**, in one append with the claim that keeps the reason for a name that
    /// resembles another.
    pub async fn rename_entity(
        &self,
        from: &EntityId,
        to: &EntityId,
        parent: Option<EntityId>,
        date: Date,
        resemblance: memory::Override<'_>,
        session: Option<&str>,
    ) -> Result<Guarded<Entity>, MemoryError> {
        let request = RenameRequest {
            caller: None,
            from: from.clone(),
            to: to.clone(),
            parent,
            day: date,
            token: resemblance.token.map(str::to_string),
            reason: resemblance.reason.map(str::to_string),
        };
        let run = session.map(str::to_string);
        let renamed = self.decide(by(None), run.clone(), move |turn| {
            let request = RenameRequest {
                caller: turn.bot().cloned(),
                ..request
            };
            let (from, to) = (&request.from, &request.to);
            if Post::from(turn.before).changes_readers(from, to) {
                let (from, to) = (from.clone(), to.clone());
                return Err(MemoryError::MailboxRenameWouldChangeWhoMayRead { from, to });
            }
            let events = prepare_rename(&turn.now, &turn.now.declared_types(), &request)?;
            turn.admit(events);
            if let Some(reason) = &kept_reason {
                let held = Reads::fields_from(&turn.now, to)?;
                let held = held.get(memory::guard::TOLD_APART_BY).map(String::as_str);
                let name = entity_named(&turn.now, to.as_str())?.name;
                let run = run.as_deref();
                let kept = memory::rename_reason::claim(to, &name, held, reason, date, run);
                // A name in the reason is no name of the rename's own.
                turn.note(kept).map_err(|refused| match refused {
                    MemoryError::Blocked { attempted, .. } => MemoryError::InvalidFact(format!(
                        "the reason names '{attempted}', and nothing is known by that name"
                    )),
                    refused => refused,
                })?;
            }
            Ok((
                entity_named(&turn.now, to.as_str())?,
                landed(Some(to), None),
            ))
        });
        answered(renamed.await)
    }

    /// **A duplicate folded into the thing it duplicates.**
    pub async fn merge(
        &self,
        folded: &EntityId,
        survivor: &EntityId,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Merge, MemoryError> {
        let (folded, survivor, caller) = (folded.clone(), survivor.clone(), caller.clone());
        let (reason, run) = (reason.map(str::to_string), session.map(str::to_string));
        let landed = format!(
            "{{\"folded\":{},\"survivor\":{}}}",
            json_text(folded.as_str()),
            json_text(survivor.as_str())
        );
        self.decide(Actor::Bot(caller.clone()), run.clone(), move |turn| {
            let reason = mention::prepared_reason(&turn.now, reason.as_deref(), true)?;
            let mut runs = turn.runs(&folded)?;
            runs.extend(turn.runs(&survivor)?);
            let request = MergeRequest {
                runs,
                folded,
                survivor,
                reason,
                day: date,
                caller,
            };
            let (plan, events) = merge_decided(&turn.now, &request, run, turn.at)?;
            let into = turn
                .now
                .handle(&plan.survivor)
                .unwrap_or_else(|| request.survivor.clone());
            if turn
                .now
                .is_the_operator(&request.folded, &turn.now.declared_types())
            {
                let (folded, survivor) = (request.folded, request.survivor);
                return Err(MemoryError::MergeWouldUnseatTheOperator { folded, survivor });
            }
            if Post::from(turn.before).changes_readers(&request.folded, &into) {
                let (folded, survivor) = (request.folded, request.survivor);
                return Err(MemoryError::MergeWouldChangeWhoMayReadMail { folded, survivor });
            }
            if memory::role_named_by(&request.folded).is_some() {
                turn.change.folded_role = Some(storage_key_in(&turn.now, &plan.folded));
            }
            let was = turn.now.clone();
            turn.push(events);
            let account = super::import::record_id(&plan.survivor, &plan.account.0);
            let survivor = turn.now.handle(&plan.survivor);
            let survivor = survivor.and_then(|handle| turn.now.entity(&handle));
            let merged = Merge {
                survivor: survivor.ok_or_else(|| MemoryError::Store("no survivor".into()))?,
                folded: request.folded,
                record: turn.fact(&account)?,
                rehomed: plan.moves.len(),
            };
            turn.fits(&was, &merged.survivor.id)?;
            fits_an_answer(turn.job.size.as_ref(), &turn.now, &merged.record, None)?;
            Ok((merged, landed))
        })
        .await
    }

    /// **The prose of a thing replaced**, answered as a reader is served it.
    pub async fn set_prose(
        &self,
        entity: &EntityId,
        prose: &str,
        session: Option<&str>,
    ) -> Result<String, MemoryError> {
        let (entity, prose) = (entity.clone(), prose.to_string());
        self.decide(by(None), session.map(str::to_string), move |turn| {
            memory::validate_write_subject_in(&turn.now.kind_set(), &entity)?;
            let prose = mention::resolved_page(&turn.now, &prose)?;
            let (handle, actor) = (entity.to_string(), turn.by.clone());
            let request = ProseRequest {
                handle,
                prose,
                actor,
            };
            let (events, stored) = prepare_set_prose(&turn.now, &request)?;
            let handle = handle_of_revision(&turn.now, &events)?;
            turn.admit(events);
            let stored =
                mention::rendered(&turn.now.kind_set(), &stored, &super::Written(&turn.now));
            turn.tell_of_a_charter(&handle)?;
            Ok((stored, landed(Some(&handle), None)))
        })
        .await
    }
}

/// The verbs on claims.
impl Writes {
    /// **A claim captured.**
    pub async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        let captured = self.decide(by(Some(&fact)), fact.session.clone(), move |turn| {
            let record = turn.capture(fact)?;
            let fact = turn.fact(&record)?;
            let landed = landed(None, Some(&fact));
            Ok((fact, landed))
        });
        answered(captured.await)
    }

    /// **A claim edited.** A renewal of a role's lease that appends nothing is kept in the
    /// heartbeat home in place (rule 743).
    pub async fn update_fact(
        &self,
        address: &FactAddress,
        patch: FactPatch,
        caller: &EntityId,
    ) -> Result<Guarded<Fact>, MemoryError> {
        let (me, address) = (self.clone(), address.clone());
        let by = job::current().map_or_else(|| Actor::Bot(caller.clone()), |job| job.actor);
        let edited = self.run(Rail::Memory, Operation::Write, async move {
            me.log.port.settle().await.map_err(MemoryError::from)?;
            if let Some(home) = &me.lease_home
                && let Some(renewed) =
                    renew_in_place(home.as_ref(), &me.lent(), &address, &patch).await?
            {
                // The renewal appended nothing: the batch has no events to read the thing from, so
                // it names the role, which is what the layers re-read.
                let touched = vec![renewed.home.clone()];
                me.log
                    .watched
                    .landed(&Landed {
                        touched,
                        names_changed: false,
                    })
                    .await;
                return Ok(renewed);
            }
            me.decided(by, patch.session.clone(), |turn| {
                let record = turn.edit(&address, patch)?;
                let landed = crate::request::claim_landed(&address.to_string(), None);
                Ok::<_, MemoryError>((turn.fact(&record)?, landed))
            })
            .await
        });
        answered(edited.await)
    }

    /// **Renew the lease on every role `run` holds**, where the last renewal is old enough to
    /// spend a write on. A heartbeat stays off the log (rule 743).
    pub async fn renew_leases(&self, run: &str, at: Timestamp) -> Result<(), MemoryError> {
        let due = self.read(|state| {
            let test = memory::filter::Test::Equals(run.to_string());
            let roles = Reads::keys_holding_from(state, ROLE_HOLDER, &test, Some(EntityKind::ROLE));
            let due = |role: EntityId| {
                let since = Reads::fields_from(state, &role).map(|held| role_state(Some(&held)));
                let kept =
                    Reads::backing_from(state, &role).map(|mut kept| kept.remove(ROLE_HOLDER));
                match (since, kept) {
                    (Ok(since), Ok(Some(kept))) if renewal_is_due(since.claimed_at, at) => {
                        Some(Ok(FactAddress::new(role, kept.fact)))
                    }
                    (Err(unread), _) | (_, Err(unread)) => Some(Err(unread)),
                    _ => None,
                }
            };
            Ok::<Vec<_>, MemoryError>(roles?.into_iter().filter_map(due).collect())
        })??;
        // A role that cannot be renewed leaves the others to be, and is answered at the end.
        let mut failed = Ok(());
        for role in due {
            let renewed = match role {
                Ok(address) => self.renew(&address, run, at).await,
                Err(unread) => Err(unread),
            };
            if renewed.is_err() {
                failed = renewed;
            }
        }
        failed
    }

    /// One lease renewed: asked again when another write came between, and left alone when the
    /// role is another run's by now.
    async fn renew(
        &self,
        address: &FactAddress,
        run: &str,
        at: Timestamp,
    ) -> Result<(), MemoryError> {
        let mut again = true;
        loop {
            let patch = RoleWrite::Renew { claimant: run, at }.patch(address.home.slug());
            match self.update_fact(address, patch, &address.home).await {
                Err(MemoryError::Conflict) if std::mem::take(&mut again) => {}
                Err(MemoryError::RoleTaken { .. } | MemoryError::RoleNotHeld { .. }) => {
                    return Ok(());
                }
                renewed => return renewed.map(drop),
            }
        }
    }

    /// **A retraction**: the claim archived and a dated account written beside it, as one append.
    pub async fn retract(
        &self,
        address: &FactAddress,
        reason: Option<&str>,
        date: Date,
        caller: &EntityId,
        session: Option<&str>,
    ) -> Result<Retraction, MemoryError> {
        let (address, reason) = (address.clone(), reason.map(str::to_string));
        let by = job::current().map_or_else(|| Actor::Bot(caller.clone()), |job| job.actor);
        self.decide(by, session.map(str::to_string), move |turn| {
            let (retracted, record) = turn.retract(&address, reason.as_deref(), date)?;
            let retraction = Retraction {
                retracted: turn.fact(&retracted)?,
                record: turn.fact(&record)?,
            };
            Ok((
                retraction,
                crate::request::claim_landed(&address.to_string(), None),
            ))
        })
        .await
    }
}

/// The app's events and the declarations.
impl Writes {
    /// **An app's event, its first claim and the spent attempt as one append.** A race for one
    /// attempt is settled by the log: a write the log moved under answers a conflict and is
    /// decided again over what the log holds now, and the winner's attempt is then answered as
    /// a repeat. The server composed the words of the event from values that cannot spell a
    /// handle, so nothing is resolved on the way in.
    pub async fn record_app_event(&self, event: AppEvent) -> Result<AppOutcome, MemoryError> {
        let app = crate::app::AppId::parse(&event.app)
            .map_err(|why| MemoryError::InvalidFact(why.to_string()))?;
        let by = job::current().map_or(Actor::App(app), |job| job.actor);
        let (run, event) = (event.entity.session.clone(), Arc::new(event));
        for _ in 0..APP_ATTEMPTS {
            let event = Arc::clone(&event);
            let decided = self.decide(by.clone(), run.clone(), move |turn| app_event(turn, &event));
            return match decided.await {
                Err(MemoryError::Conflict) => continue,
                Err(blocked @ MemoryError::Blocked { .. }) => {
                    Ok(AppOutcome::Landed(Box::new(answered(Err(blocked))?)))
                }
                outcome => outcome,
            };
        }
        Err(MemoryError::Conflict)
    }

    pub async fn declare_type(
        &self,
        declared: types::DeclaredType,
        by_session: Option<&str>,
    ) -> Result<types::DeclaredType, MemoryError> {
        let declared = self.declare(declared, by_session, None).await;
        declared.map(|change| change.declared)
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
        let run = by_session.map(str::to_string);
        self.decide(by(None), run.clone(), move |turn| {
            turn.change.spends_unchanged = true;
            let kinds = turn.now.kind_set();
            let (mut declared, mut moved) = (declared, Vec::new());
            // Validate before the override; shipped and numbering refusals follow it.
            if let Some(FoldOverride { token, reason }) = &override_words {
                types::validate_type_in(&kinds, &declared)?;
                declared = declared.normalized();
                moved = type_change::fold_moves_on_held_keys(&turn.now, &declared);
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
            let (declared, events) =
                type_change::prepare_declare_type(&turn.now, &declared, &kinds, turn.at, run)?;
            turn.push(events);
            let landed = format!("{{\"name\":{}}}", json_text(&declared.name));
            Ok((TypeDeclaration { declared, moved }, landed))
        })
        .await
    }
}

/// The attempt's row decides before anything is written, and is written in the batch of the
/// event it records.
fn app_event(turn: &mut Turn<'_>, event: &AppEvent) -> Result<(AppOutcome, String), MemoryError> {
    if event.first.subject != event.entity.id {
        return Err(MemoryError::InvalidFact(format!(
            "the first claim is about {}, and the thing being made is {}",
            event.first.subject, event.entity.id
        )));
    }
    let key = AppKey {
        app_id: event.app.clone(),
        event_key: event.attempt.clone(),
    };
    if let Some(attempt) = turn.before.ledger.app(&key) {
        let outcome = match attempt.digest == event.digest {
            true => AppOutcome::Repeat(attempt.landed.clone()),
            false => AppOutcome::Conflict,
        };
        return Ok((outcome, String::new()));
    }
    let entity = turn.make(&event.entity)?;
    let record = turn.capture(event.first.clone())?;
    let fact = turn.fact(&record)?;
    let landed = landed(Some(&entity.id), Some(&fact));
    turn.change
        .beside
        .push(Member::Ledger(LedgerEvent::AppAttemptCommitted(
            AppAttempt {
                key,
                digest: event.digest.clone(),
                landed: landed.clone(),
                written_at: turn.at,
            },
        )));
    Ok((
        AppOutcome::Landed(Box::new(Guarded::Written((entity, fact)))),
        landed,
    ))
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
