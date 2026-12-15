//! **The request and app ledgers on the commit path.** A write that carries a
//! request id, and an app write that carries an attempt, append their ledger
//! events to the event log inside the transaction that stores the write, so the
//! write and the record that it happened commit or roll back as one. A read of
//! either ledger is answered from the [`State`] this type holds (decision log
//! 292); the old tables are not read after [`Seam::open`], and not written at all.
//!
//! **The seam belongs to the writer** (see [`Writer::ensure_seam`]): every job of
//! the one writer reaches it through the job's own context, so the 62 commit
//! sites keep their signature. A covered commit that finds no seam fails; it
//! never falls back to the old tables.
//!
//! **No tail read on the write path.** The log's head is the one the log handle
//! holds in memory ([`DoltLog::head_in`]). After a commit whose outcome is not
//! known, the seam is `behind`: the next use replays the log from the position it
//! applied through, which settles the unknown batch before anything is built on
//! the held state.
//!
//! **A batch is a list of members**, so a later family can add its events to the
//! same transaction's batch before it is sealed.

use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Instant;

use jiff::Timestamp;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::projection::{Member, State as Projection};
use jojobot_domain::log::sessions::{Change, SessionEvent};
use jojobot_domain::log::{Append, BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::{LedgerEvent, State};
use jojobot_domain::session::SessionState;
use sqlx::{MySql, Transaction};

use crate::dolt_log::{DoltLog, Staged};
use crate::ledger_log::{
    LedgerError, READ_BOUND, REPRESENTATION_VERSION, codec, refused, unreadable,
};
use crate::writer::{Writer, sql};

mod write_port;

#[allow(unused_imports)]
pub(crate) use write_port::{SeamPort, WriterPort};

#[cfg(test)]
mod capture_io_tests;

#[cfg(test)]
mod claims_tests;

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod emission_tests;

#[cfg(test)]
mod handoff_tests;

#[cfg(test)]
mod generation_tests;

#[cfg(test)]
mod import_tests;

#[cfg(test)]
mod kind_set_tests;

#[cfg(test)]
mod two_families_tests;

#[cfg(test)]
mod family_tests;

#[cfg(test)]
mod after_append_tests;
#[cfg(test)]
mod app_event_tests;
#[cfg(test)]
mod declare_type_tests;
#[cfg(test)]
mod declared_read_tests;
#[cfg(test)]
mod entity_receipt_tests;
#[cfg(test)]
mod follower_tests;
#[cfg(test)]
mod graph_walk_tests;
#[cfg(test)]
mod kind_set_verbs_tests;
#[cfg(test)]
mod logstore_tests;
#[cfg(test)]
mod mention_contract_tests;
#[cfg(test)]
mod mention_step_tests;
#[cfg(test)]
mod second_claim_tests;
#[cfg(test)]
mod served_state_tests;
#[cfg(test)]
mod supplied_edit_tests;
#[cfg(test)]
mod write_result_links_tests;

#[cfg(test)]
mod claim_state_tests;
#[cfg(test)]
mod refused_composite_tests;
#[cfg(test)]
mod retained_fold_tests;
#[cfg(test)]
mod rows_submit_tests;

/// **The batch id prefix of the claims import.** A log that holds a batch with
/// this prefix holds a completed import; until it does, no claims event is staged
/// (see [`Seam::stage_with`]).
pub(crate) const CLAIMS_IMPORT_PREFIX: &str = "claims-import:";

/// Bounds the encoded import row and a replay page of READ_BOUND batches.
const CLAIMS_IMPORT_BATCH_SIZE: usize = 128;

struct HoldTimer(Instant, prometheus_client::metrics::histogram::Histogram);

impl Drop for HoldTimer {
    fn drop(&mut self) {
        self.1.observe(self.0.elapsed().as_secs_f64());
    }
}

fn measured<T>(site: &'static str, take: impl FnOnce() -> T) -> (T, HoldTimer) {
    let [wait, hold] = crate::observe::SEAM_LOCK_HISTOGRAMS
        .each_ref()
        .map(|family| family.get_or_create(&[("site", site)]).clone());
    let started = Instant::now();
    let guard = take();
    let acquired = Instant::now();
    wait.observe(acquired.duration_since(started).as_secs_f64());
    (guard, HoldTimer(acquired, hold))
}

struct Held {
    /// **The claims family's state, held beside the ledgers'.** One replay of the
    /// log fills both, because the log holds every family's members and a batch
    /// may carry both (one batch per ordinary write transaction).
    projection: Projection,
    /// The position of the last batch applied to `state`.
    applied: Position,
    /// **The position of the last batch whose claims members `claims` applied.**
    /// It follows `applied` while every claims member reads. A claims member the
    /// process cannot read (a declaration naming a kind the set does not hold yet)
    /// stops it, and `claims_unreadable` says why: the ledgers go on, the claims
    /// state stays at the last batch it could read whole, and
    /// [`Seam::settle_claims`] reads on from here once the member can be read.
    claims_applied: Position,
    /// Why the claims state stopped behind the log, while it is behind.
    claims_unreadable: Option<String>,
    /// A commit's outcome was not known: the log may hold a batch `state` has not
    /// applied.
    behind: bool,
    /// A committed apply failed: no read may use the partial image before replay.
    replay_required: bool,
    /// **The ledger and claims members a catch-up has applied**, counted. A write built on
    /// this State and met by a moved head reads the count to learn whether what moved the
    /// head was another family's (the State it was built on is the same) or this one's
    /// (it is not).
    caught_up_members: u64,
    /// **The log holds a completed claims import**: a batch whose id has the
    /// [`CLAIMS_IMPORT_PREFIX`]. A claims event staged before it would make the
    /// import skip the history it covers, so none is staged until this is set.
    claims_import: bool,
}

impl Held {
    fn invalidate(&mut self) {
        self.replay_required = true;
        self.behind = true;
    }

    /// **Apply the claims members of the batch that ends at `last`**, all of them or
    /// none. A batch at or before `claims_applied` was applied already (the claims
    /// state may have read ahead of the ledgers' cursor). While the claims state is
    /// behind the log nothing more is applied, so it never skips a batch it could
    /// not read; a batch that cannot be read stops it there and says why.
    fn take_claims(
        &mut self,
        last: Position,
        claims: Result<Vec<(Position, Event<ClaimEvent>)>, String>,
    ) {
        if last <= self.claims_applied || self.claims_unreadable.is_some() {
            return;
        }
        match claims {
            Ok(events) => {
                for (position, event) in &events {
                    crate::claims_log::apply(
                        Arc::make_mut(&mut self.projection.claims),
                        event,
                        *position,
                    );
                }
                self.claims_applied = last;
            }
            Err(why) => self.claims_unreadable = Some(why),
        }
    }
}

#[cfg(test)]
type WhileEncoding = Box<dyn Fn(&Seam) + Send + Sync>;

pub(crate) struct Seam {
    /// **The log, as the port every store of it answers**: the boot, the catch-up and a
    /// write's append go through it. Over the rows it is [`RowsLog`]; over any other
    /// store of the log (the in-memory log of a case) it is that store.
    store: Arc<dyn LogStore>,
    /// **The rows' own log**, for the families that still stage a batch inside a SQL
    /// transaction until 9.3.6. None over a store that has no rows.
    rows: Option<DoltLog>,
    /// **The store whose history marks where a session starts and ends.** None over a
    /// store of the log that keeps no history.
    marks: Option<sql::Pool>,
    /// Where a case sends the marks instead, so that a mark can fail while writes land.
    #[cfg(test)]
    pub(crate) marks_to: std::sync::OnceLock<sql::Pool>,
    held: RwLock<Held>,
    /// **The teaching half of the State the boot restored, with the position the boot restored
    /// it at**, held for the teaching ledger to take once. One boot serves every family, so the
    /// teaching ledger does not boot again. The position stays the boot's: the seam's own cursor
    /// moves with later commits and recovery, and a State paired with a cursor past it would
    /// start beyond an event it never applied.
    teaching: Mutex<Option<(jojobot_domain::teaching::events::State, Position)>>,
    /// What the boot that opened the seam did. The snapshot keeper counts coverage from it,
    /// and the cases that hold a boot to what it must not replay read it.
    boot: crate::log_snapshot::BootReport,
    /// How many batches `catch_up` has read and applied: a seam that booted to the log's head
    /// reads none at its open, and a cursor that restarted at zero would read the whole prefix.
    #[cfg(test)]
    reread: std::sync::atomic::AtomicU64,
    /// What a case does while a snapshot is encoded.
    #[cfg(test)]
    while_encoding: std::sync::OnceLock<WhileEncoding>,
}

/// **The log as the boot reads it from inside the seam's own open.** The open already runs as a
/// job of the writer, so it reads through the log handle and not through the writer's queue,
/// which it would wait on for ever. A write that commits through the seam ([`Seam::submit`])
/// appends here too, in a transaction of the job that is running, never through the writer's queue.
pub(crate) struct RowsLog(DoltLog, sql::Pool);

impl RowsLog {
    pub(crate) fn new(log: DoltLog, pool: sql::Pool) -> Self {
        Self(log, pool)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::LogStore for RowsLog {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.0.validity().await
    }

    /// **Append as the log's own writer does, inside the job that is running.** The writer runs
    /// a nested call in the job it is in (`Writer::run` awaits it where it stands), so the
    /// append stages and commits in that job's transaction and fence, and a commit whose
    /// outcome is not known marks the log uncertain and answers the port's `Indeterminate`:
    /// the seam goes behind and settles before its next write. Outside a job of a writer
    /// there is nothing to share, and the append is refused.
    async fn append(
        &self,
        expected_head: Position,
        batch: &SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        let Some(writer) = Writer::current() else {
            return Err(jojobot_domain::log::LogError::Store(
                "a write commits through the seam inside a job of the writer".into(),
            ));
        };
        crate::writer_log::WriterLog::over(writer, self.1.clone(), self.0.clone())
            .append(expected_head, batch)
            .await
    }

    async fn read_from(
        &self,
        position: Position,
        bound: usize,
    ) -> Result<Vec<SealedBatch>, jojobot_domain::log::LogError> {
        self.0.read_from(position, bound).await
    }

    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        match self.0.load_snapshot().await {
            // **A store opened before its migrations ran holds no snapshot table**: the upgrade
            // gate and a restore open the log over a recording older than it. There is nothing
            // to restore there, so the boot replays the log from zero. The serving boot opens
            // the seam after the migrations, where the table is always held.
            Err(jojobot_domain::log::LogError::Store(why)) if why.contains("table not found") => {
                Ok(None)
            }
            other => other,
        }
    }

    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        let mut tx = self
            .1
            .writer()
            .begin()
            .await
            .map_err(sql::store_error::<jojobot_domain::log::LogError>)?;
        match DoltLog::put_snapshot(&mut tx, snapshot).await {
            // A pre-migration reader has no snapshot table yet, as in load_snapshot.
            Err(jojobot_domain::log::LogError::Store(why)) if why.contains("table not found") => {
                let _ = tx.rollback().await;
                Ok(())
            }
            Err(error) => {
                let _ = tx.rollback().await;
                Err(error)
            }
            Ok(()) => sql::commit(tx)
                .await
                .map_err(sql::store_error::<jojobot_domain::log::LogError>),
        }
    }
}

/// The words that mark `member` in the store's history, when it starts or ends a session.
fn session_boundary(state: &Projection, member: &Member) -> Option<String> {
    let Member::Sessions(event) = member else {
        return None;
    };
    let (run, how) = match &event.payload {
        SessionEvent::SessionStarted(started) => (&started.run, "opened"),
        SessionEvent::SessionChanged {
            run,
            change: Change::State { state, .. },
            ..
        } => match state {
            SessionState::Wrapped => (run, "ended wrapped"),
            SessionState::Abandoned => (run, "ended abandoned"),
            SessionState::Active => return None,
        },
        _ => return None,
    };
    let bot = jojobot_domain::log::sessions::session(&state.sessions, run)
        .ok()?
        .bot;
    let bot = state
        .claims
        .handle(&bot)
        .map_or(bot.0, |handle| handle.to_string());
    Some(format!("session {} ({bot}) {how}", run.0))
}

/// **Events staged in the caller's transaction.** Call [`Pending::committed`]
/// after the COMMIT is acknowledged and [`Pending::unknown`] when its outcome is
/// not known. Dropped any other way, the transaction rolled back and nothing
/// changed.
pub(crate) struct Pending {
    seam: Arc<Seam>,
    staged: Staged,
    events: Vec<LedgerEvent>,
    /// The claims events of the transaction, as the log stores them.
    claims: Vec<Event<ClaimEvent>>,
    members: Vec<Member>,
    /// The log position of the first claims event: the others follow it in order.
    claims_from: u64,
    /// The transaction is the claims import: its commit sets `claims_import`.
    imported: bool,
    last: Position,
}

impl Pending {
    pub(crate) fn committed(self) {
        self.staged.committed();
        self.seam.applied_commit(
            &self.events,
            &self.claims,
            &self.members,
            self.claims_from,
            self.imported,
            self.last,
        );
    }

    pub(crate) fn unknown(self) {
        self.staged.unknown();
        self.seam.lock_mut("staged_unknown").0.behind = true;
    }
}

impl Seam {
    fn lock(&self, site: &'static str) -> (RwLockReadGuard<'_, Held>, HoldTimer) {
        measured(site, || {
            self.held.read().expect("the ledger state is not poisoned")
        })
    }

    fn lock_mut(&self, site: &'static str) -> (RwLockWriteGuard<'_, Held>, HoldTimer) {
        measured(site, || {
            self.held.write().expect("the ledger state is not poisoned")
        })
    }

    /// The rows' own log, for a write that stages in a transaction.
    pub(super) fn rows(&self) -> Result<&DoltLog, LedgerError> {
        self.rows.as_ref().ok_or_else(|| {
            LedgerError::Refused("this seam has no rows to stage a transaction in".into())
        })
    }

    /// **Apply a batch the log acknowledged to the held State.** The one place a
    /// committed write reaches the State, for a batch staged in a transaction and a
    /// batch appended through the port alike.
    fn applied_commit(
        &self,
        events: &[LedgerEvent],
        claims: &[Event<ClaimEvent>],
        members: &[Member],
        claims_from: u64,
        imported: bool,
        last: Position,
    ) {
        let (mut held, hold) = self.lock_mut("apply");
        for event in events {
            if let Err(error) = held.projection.apply_ledger(event) {
                // The events were built from this state, so this does not happen;
                // the log holds them and a restart replays them the same way.
                tracing::error!(%error, "a committed ledger event could not be applied");
                held.invalidate();
                return;
            }
        }
        // A write that carries claims is refused while the claims state is behind
        // (see `stage_with`), so a batch with claims is applied only to a state
        // that is current; a ledger-only batch leaves a state that is behind as
        // it was.
        if imported {
            held.claims_import = true;
        }
        if held.claims_unreadable.is_none() {
            for (index, claim) in claims.iter().enumerate() {
                let position = Position(claims_from + index as u64);
                crate::claims_log::apply(
                    Arc::make_mut(&mut held.projection.claims),
                    claim,
                    position,
                );
            }
            held.claims_applied = last;
        }
        for (index, member) in members.iter().enumerate() {
            let position = Position(claims_from + claims.len() as u64 + index as u64);
            if let Err(error) = held.projection.apply(member, position) {
                tracing::error!(%error, "a committed family member could not be applied");
                held.invalidate();
                return;
            }
        }
        held.applied = last;
        drop((held, hold));
        if let Some(writer) = Writer::current() {
            writer.publish(crate::writer::publish::Change::Appended(
                jojobot_domain::log::Range {
                    first: Position(claims_from - events.len() as u64),
                    last,
                },
            ));
        }
    }

    /// **Mark in the store's own history where the sessions of a committed batch start or
    /// end** (rule 197). The job that commits the batch answers its caller and then makes
    /// the mark. The next job starts after the mark, so no later write is in it, and a call
    /// that has more to write after the boundary waits for it. A mark that fails only logs.
    /// Only a live write comes here, so the sessions an import brings in mark nothing. A
    /// commit whose acknowledgement is lost is marked when the catch-up of the same job
    /// reads it back; if that catch-up fails, nothing marks it.
    fn mark_sessions(&self, members: &[Member]) {
        let (Some(pool), Some(writer)) = (self.marks.clone(), Writer::current()) else {
            return;
        };
        let boundaries: Vec<String> = {
            let (held, _hold) = self.lock("session_mark");
            members
                .iter()
                .filter_map(|member| session_boundary(&held.projection, member))
                .collect()
        };
        if boundaries.is_empty() {
            return;
        }
        // One batch is one change to the store, so one mark names every boundary in it.
        let boundary = boundaries.join("; ");
        #[cfg(test)]
        let pool = self.marks_to.get().cloned().unwrap_or(pool);
        writer.after_answer(async move { crate::dolt::snapshot(&pool.writer(), &boundary).await });
    }

    /// Whether the log holds `batch` right after `head`. A read that fails says no.
    async fn landed(&self, head: Position, batch: &SealedBatch) -> bool {
        self.store.read_from(head, 1).await.is_ok_and(|found| {
            found
                .first()
                .is_some_and(|first| first.header().batch_id == batch.header().batch_id)
        })
    }

    /// **Commit a write as one append through the log port** (the way the teaching
    /// family commits): the ledger and claims events are sealed as one batch at the head
    /// the seam holds and appended. A committed append applies to the State; an append
    /// whose outcome is not known leaves the seam behind, so the next write settles from
    /// the log before it builds on the State; a head that has moved (another family
    /// appended) is read up to and the batch sealed again, once.
    ///
    /// **The caller serializes writes on one seam.** `submit` is called inside the
    /// writer's job, so no second write is decided or committed between this write's
    /// decision and its append. The conflict check below sees a head that a catch-up
    /// moved; a batch this seam committed itself (`applied_commit`) does not count as
    /// one, because under that serialization it cannot happen between decide and append.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) async fn submit(
        self: &Arc<Self>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        self.submit_with(None, events, claims, at).await
    }

    /// **Commit a write that spends the id of its call**, in the same batch. The ledger
    /// event is built here, at seal time, by [`events::spend`](jojobot_domain::request::events::spend)
    /// over the State the batch is sealed on, so a resealed batch is checked again over
    /// a State that holds the batch that moved the head. A commit spends the id for the
    /// call; a commit whose outcome is not known leaves the id unspent for this call and
    /// the seam behind, so the next call settles from the log first and a resend finds
    /// the id and answers as a repeat; any other failure hands the id back.
    pub(crate) async fn submit_with(
        self: &Arc<Self>,
        receipt: Option<(Reservation, String)>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        self.submit_members(receipt, events, claims, Vec::new(), at)
            .await
    }

    /// Each log-owned family joins the call's ledger and claims in this one batch.
    pub(crate) async fn submit_members(
        self: &Arc<Self>,
        receipt: Option<(Reservation, String)>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        let outcome = self
            .submit_attempts(receipt.as_ref(), events, claims, members, at)
            .await;
        match (outcome, receipt) {
            (Ok(Some(key)), Some((reservation, landed))) => {
                reservation.spent_as(key, landed);
                Ok(())
            }
            (Ok(_), Some((reservation, _))) => {
                reservation.spent();
                Ok(())
            }
            (Ok(_), None) => Ok(()),
            (Err(error), Some((reservation, _))) => {
                reservation.failed();
                Err(error)
            }
            (Err(error), None) => Err(error),
        }
    }

    /// The ledger events of this attempt: what the caller sent and the event that
    /// spends the id, built over the State as it is now, and the key it is filed under.
    fn with_receipt(
        &self,
        receipt: Option<&(Reservation, String)>,
        events: &[LedgerEvent],
        at: Timestamp,
    ) -> Result<
        (
            Vec<LedgerEvent>,
            Option<jojobot_domain::request::events::RequestKey>,
        ),
        LedgerError,
    > {
        let mut all = events.to_vec();
        let Some((reservation, landed)) = receipt else {
            return Ok((all, None));
        };
        let spent =
            self.spend_id(reservation, landed.clone(), at)
                .map_err(|error| match error {
                    // The id is spent, or a batch another family sealed spent it: the write
                    // was not committed, and sending it again finds the id.
                    jojobot_domain::request::events::NotSpent::Spent => LedgerError::Conflict,
                    other => LedgerError::Refused(other.to_string()),
                })?;
        all.push(spent.event);
        Ok((all, Some(spent.key)))
    }

    /// **Spend the id of a call over the State a write is decided on.** The ledger is
    /// the one the seam holds; the claims State is the one a transaction in flight
    /// prepared, when there is one, else the one the seam holds, so a bot made in the
    /// transaction answers. The one place a request id is spent (rule 498): the batch
    /// a write appends through the port and the transaction a covered write commits
    /// both call it.
    pub(crate) fn spend_id(
        &self,
        reservation: &Reservation,
        landed: String,
        at: Timestamp,
    ) -> Result<jojobot_domain::request::events::Spend, jojobot_domain::request::events::NotSpent>
    {
        let part = reservation
            .part()
            .map(|name| (name.to_string(), reservation.note().map(str::to_string)));
        let (held, _hold) = self.lock("spend_id");
        jojobot_domain::request::events::spend(
            &held.projection.ledger,
            &held.projection.claims,
            reservation.request(),
            part,
            landed,
            at,
        )
    }

    async fn submit_attempts(
        self: &Arc<Self>,
        receipt: Option<&(Reservation, String)>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<Option<jojobot_domain::request::events::RequestKey>, LedgerError> {
        self.admit(&events, &claims).await?;
        let claims = self.checked_claims(self.numbered(claims, at))?;
        let members = self.checked_members(members)?;
        for attempt in 0..2 {
            let (all, key) = self.with_receipt(receipt, &events, at)?;
            self.lock("commit_check")
                .0
                .projection
                .ledger
                .check(&all)
                .map_err(|error| LedgerError::Refused(error.to_string()))?;
            let head = self.lock("commit_head").0.applied;
            let batch = Self::seal(head.0, &all, &claims, &members, at, None)?;
            match self.store.append(head, &batch).await {
                Ok(Append::Committed(range)) => {
                    self.applied_commit(
                        &all,
                        &claims,
                        &members,
                        batch.range().first.0 + all.len() as u64,
                        false,
                        range.last,
                    );
                    self.mark_sessions(&members);
                    return Ok(key);
                }
                Ok(Append::DefinitelyNotCommitted) => {
                    return Err(LedgerError::Store(
                        "the write was not committed; send it again".into(),
                    ));
                }
                Ok(Append::Indeterminate) | Err(jojobot_domain::log::LogError::Indeterminate) => {
                    self.lock_mut("commit_unknown").0.behind = true;
                    // **A lost acknowledgement is recovered in this job**, before the
                    // answer: the store fences the connection that sent the write, and the
                    // catch-up reads what the log holds, so a read that follows is not
                    // served from before a write that landed. A catch-up that fails
                    // leaves the seam behind, and the next write settles it as before.
                    if self.catch_up().await.is_ok() && self.landed(head, &batch).await {
                        self.mark_sessions(&members);
                    }
                    return Err(LedgerError::Indeterminate);
                }
                Err(jojobot_domain::log::LogError::Conflict) => {
                    // The second conflict is the log busy, not a State that moved: the
                    // write was not committed and sending it again is safe.
                    if attempt == 1 {
                        break;
                    }
                    let before = self.lock("conflict_before").0.caught_up_members;
                    self.catch_up().await?;
                    // **Another family's batch moved the head, and sealing again is safe**:
                    // the State this write was built on is the State now. A batch of this
                    // family's own moved it past what the write was decided over, so the
                    // caller decides it again (rule 130: a second writer is never papered over).
                    if self.lock("conflict_after").0.caught_up_members != before {
                        return Err(LedgerError::Conflict);
                    }
                }
                Err(error) => return Err(refused(error)),
            }
        }
        Err(LedgerError::Store(
            "the log moved under the write twice; send it again".into(),
        ))
    }

    /// **Boot from the snapshot and the tail of the log, and fill an empty ledger once from the
    /// old tables.** The head is read on the writer's connection, which takes the one-writer
    /// lock first. The boot restores the whole State, teaching, ledgers and claims, from the
    /// snapshot the log holds and replays only the batches after it; with no snapshot it
    /// replays from zero. This is the one boot of the process.
    pub(crate) async fn open(writer: &Writer, pool: &sql::Pool) -> Result<Arc<Self>, LedgerError> {
        let log = writer.shared_log(pool);
        let mut tx = pool
            .writer()
            .begin()
            .await
            .map_err(|e| LedgerError::Store(sql::why(&e)))?;
        let settled = log.settle_on(&mut tx).await;
        let _ = tx.rollback().await;
        settled.map_err(refused)?;
        let seam = Box::pin(Self::booted(log, pool)).await?;
        seam.catch_up().await?;
        crate::claims_log::report_replay(&seam.lock("boot_report").0.projection.claims);
        Ok(seam)
    }

    /// **The seam over the State the boot restored.** The booted State is held by value only in
    /// this function, so a caller that awaits it boxed does not carry the State in its own
    /// future.
    async fn booted(log: DoltLog, pool: &sql::Pool) -> Result<Arc<Self>, LedgerError> {
        // **The boot reads the log's identity**, which a log being opened for the first time
        // does not hold yet: this makes it, as it is made when the log opens, and it is idempotent.
        log.create_validity().await.map_err(refused)?;
        let store: Arc<dyn LogStore> = Arc::new(RowsLog::new(log.clone(), pool.clone()));
        Self::assembled(store, Some(log), Some(pool.clone())).await
    }

    /// **The seam over a log that is only a [`LogStore`]**: no rows, no transaction. It
    /// boots from the snapshot and the tail as the rows' seam does, and a write commits
    /// through [`Seam::submit`].
    #[cfg(any(test, feature = "testing"))]
    pub(crate) async fn over(store: Arc<dyn LogStore>) -> Result<Arc<Self>, LedgerError> {
        let seam = Box::pin(Self::assembled(store, None, None)).await?;
        seam.catch_up().await?;
        Ok(seam)
    }

    async fn assembled(
        store: Arc<dyn LogStore>,
        rows: Option<DoltLog>,
        marks: Option<sql::Pool>,
    ) -> Result<Arc<Self>, LedgerError> {
        let crate::log_snapshot::Boot {
            state: booted,
            position,
            claims_applied,
            claims_unreadable,
            claims_import_batch,
            report,
            ..
        } = Box::pin(crate::log_snapshot::boot(&*store))
            .await
            .map_err(refused)?;
        // The teaching ledger takes a copy and follows its own cursor. The seam keeps the
        // family too, because a snapshot is taken from this State and holds every family.
        let teaching = (*booted.teaching).clone();
        // **The import is known from its event**: a State restored from a snapshot that covers
        // it holds the completed import, and a replay reads the event.
        let claims_import = claims_import_batch || booted.claims.import_completed();
        Ok(Arc::new(Self {
            store,
            rows,
            marks,
            #[cfg(test)]
            marks_to: std::sync::OnceLock::new(),
            held: RwLock::new(Held {
                projection: booted,
                applied: position,
                claims_applied,
                claims_unreadable,
                behind: false,
                replay_required: false,
                caught_up_members: 0,
                claims_import,
            }),
            teaching: Mutex::new(Some((teaching, position))),
            boot: report,
            #[cfg(test)]
            reread: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            while_encoding: std::sync::OnceLock::new(),
        }))
    }

    /// **The teaching State the boot restored, once, at the position the boot restored it at.**
    /// The teaching ledger takes it and reads the batches after that position; a second call
    /// finds none and the ledger boots on its own.
    pub(crate) fn take_teaching(
        &self,
    ) -> Option<(jojobot_domain::teaching::events::State, Position)> {
        self.teaching
            .lock()
            .expect("the teaching half is not poisoned")
            .take()
    }

    /// Whether the State has applied every batch through `head`, and no commit of unknown
    /// outcome may have left it behind.
    pub(crate) fn holds_through(&self, head: Position) -> bool {
        let (held, _hold) = self.lock("holds_through");
        !held.behind && held.applied >= head
    }

    /// **The State as a snapshot stores it**, and the position it is whole at.
    ///
    /// A State that may have missed a batch, or whose claims stopped at a member this build
    /// cannot read, is refused: a boot that restored it would serve claims the log has moved
    /// past.
    ///
    /// **The lock is held only to take the State's pointers**, so neither a read nor a write
    /// waits for the encode. A write that lands meanwhile copies the one family it changes.
    pub(crate) fn encoded(&self) -> Result<(Vec<u8>, Position), jojobot_domain::log::LogError> {
        let refuse = |why: String| Err(jojobot_domain::log::LogError::Store(why));
        let (state, applied) = {
            let (held, _hold) = self.lock("snapshot");
            if held.behind {
                return refuse("no snapshot is taken while the State is behind the log".into());
            }
            if let Some(why) = &held.claims_unreadable {
                tracing::warn!(
                    reason = %why,
                    "NO SNAPSHOT TAKEN — a claims member of the log cannot be read by this build"
                );
                return refuse(format!(
                    "no snapshot is taken while a claims member is unreadable: {why}"
                ));
            }
            (held.projection.clone(), held.applied)
        };
        #[cfg(test)]
        if let Some(during) = self.while_encoding.get() {
            during(self);
        }
        let began = Instant::now();
        match serde_json::to_vec(&state) {
            Ok(blob) => {
                tracing::info!(
                    encoded_bytes = blob.len(),
                    encode_ms = began.elapsed().as_millis() as u64,
                    "served State encoded"
                );
                Ok((blob, applied))
            }
            Err(error) => refuse(error.to_string()),
        }
    }

    /// What the boot that opened the seam did.
    pub(crate) fn boot_report(&self) -> &crate::log_snapshot::BootReport {
        &self.boot
    }

    /// The batches `catch_up` has read since the seam opened.
    #[cfg(test)]
    pub(crate) fn batches_reread(&self) -> u64 {
        self.reread.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Apply every committed batch after the position applied through.
    pub(crate) async fn catch_up(&self) -> Result<(), LedgerError> {
        {
            let (mut held, _hold) = self.lock_mut("catch_up_reset");
            if held.replay_required {
                // A failed batch may have changed any family. Replaying its tail over
                // that partial image can apply an event twice.
                held.projection = Projection::default();
                held.applied = Position(0);
                held.claims_applied = Position(0);
                held.claims_unreadable = None;
                held.claims_import = false;
            }
        }
        loop {
            let from = self.lock("catch_up_cursor").0.applied;
            let batches = self
                .store
                .read_from(from, READ_BOUND)
                .await
                .map_err(refused)?;
            if batches.is_empty() {
                let (mut held, _hold) = self.lock_mut("catch_up_finish");
                held.behind = false;
                held.replay_required = false;
                return Ok(());
            }
            let (mut held, _hold) = self.lock_mut("catch_up_apply");
            for batch in batches {
                #[cfg(test)]
                self.reread
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if is_claims_import(&batch) {
                    held.claims_import = true;
                }
                // A member of the ledger family is applied to the ledgers, and a
                // ledger member that cannot be read fails the seam. A member of the
                // claims family is gathered for the claims state, and one that
                // cannot be read does NOT fail the seam: every write that spends a
                // request id needs the ledgers, and the claims can catch up later.
                let mut claims = Vec::new();
                let mut teachings = Vec::new();
                let mut families = Vec::new();
                let mut family_positions = Vec::new();
                let mut unreadable_claim = None;
                for (index, member) in batch.members().iter().enumerate() {
                    let Some(event) = codec::decode_own(member).map_err(unreadable)? else {
                        if let Some(event) = crate::teaching_log::codec::decode_own(member)
                            .map_err(|error| LedgerError::Store(error.to_string()))?
                        {
                            teachings.push(event);
                            continue;
                        }
                        if let Some(member) = crate::family_codec::decode_member(member)
                            .map_err(|error| LedgerError::Store(error.to_string()))?
                        {
                            families.push(member);
                            family_positions.push(Position(batch.range().first.0 + index as u64));
                            continue;
                        }
                        match crate::claims_log::codec::decode_own(member) {
                            Ok(Some(claim)) => {
                                claims.push((Position(batch.range().first.0 + index as u64), claim))
                            }
                            Ok(None) => {}
                            Err(error) => {
                                unreadable_claim.get_or_insert_with(|| error.to_string());
                            }
                        }
                        continue;
                    };
                    held.projection
                        .apply_ledger(&event)
                        .map_err(|error| LedgerError::Store(error.to_string()))?;
                    held.caught_up_members += 1;
                }
                held.projection
                    .check_members(&families)
                    .map_err(|error| LedgerError::Store(error.to_string()))?;
                for (member, position) in families.iter().zip(family_positions) {
                    held.projection
                        .apply(member, position)
                        .map_err(|error| LedgerError::Store(error.to_string()))?;
                }
                // Not counted below: no write is decided over the teaching family.
                for event in &teachings {
                    Arc::make_mut(&mut held.projection.teaching).apply(event);
                }
                held.caught_up_members += (claims.len() + families.len()) as u64;
                // A claims member that could not be read moved the head with no
                // change to the claims State, which is as much a move past what a
                // write was decided over as one that applied.
                if unreadable_claim.is_some() {
                    held.caught_up_members += 1;
                }
                held.take_claims(
                    batch.range().last,
                    match unreadable_claim {
                        None => Ok(claims),
                        Some(why) => Err(why),
                    },
                );
                held.applied = batch.range().last;
                if let Some(writer) = Writer::current() {
                    writer.publish(crate::writer::publish::Change::Appended(batch.range()));
                }
            }
        }
    }

    /// Stage `events` as one batch in `tx`, against the head the log holds.
    #[cfg(test)]
    pub(crate) async fn stage(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        events: Vec<LedgerEvent>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        self.stage_with(tx, events, Vec::new(), at).await
    }

    /// **Stage the events of two families as one batch in `tx`**: one batch per
    /// transaction, the ledger members first and the claims members after them.
    /// The claims events are read back through their codec before anything is
    /// staged, so an event the log could not read again is refused here, before
    /// the transaction commits, and never after it.
    ///
    /// **A claims event is refused while the log holds no completed claims
    /// import** (see [`CLAIMS_IMPORT_PREFIX`]); a write of the ledgers alone goes on.
    pub(crate) async fn stage_with(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        self.stage_batch(tx, events, claims, Vec::new(), at).await
    }

    /// **Stage the claims import as bounded batches in `tx`**. Every batch has
    /// the import prefix and its index; the one transaction makes them visible
    /// together. Only its last staged head is acknowledged after that commit.
    pub(crate) async fn stage_import(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        self.settle().await?;
        self.settle_claims().await?;
        if self.lock("import_check").0.claims_import {
            return Err(LedgerError::Refused(
                "the log already holds a completed claims import".into(),
            ));
        }
        // Admission covers the whole import, including bindings that straddle
        // a batch boundary, before its first stored row is staged.
        // The import carries the numbers its rows held, and none is made for it.
        let claims = self.checked_claims(claims)?;
        let mut head = Position(self.rows()?.head_in(tx).await.map_err(refused)?);
        let claims_from = head.0 + 1;
        let mut staged = None;
        for (index, chunk) in claims.chunks(CLAIMS_IMPORT_BATCH_SIZE).enumerate() {
            let batch = Self::seal(head.0, &[], chunk, &[], at, Some(index))?;
            staged = Some(
                match index {
                    0 => self.rows()?.stage(tx, head, &batch).await,
                    _ => self.rows()?.stage_after(tx, head, &batch).await,
                }
                .map_err(refused)?,
            );
            head = batch.range().last;
        }
        Ok(Pending {
            seam: Arc::clone(self),
            staged: staged.ok_or_else(|| refused(jojobot_domain::log::LogError::InvalidBatch))?,
            events: Vec::new(),
            claims,
            members: Vec::new(),
            claims_from,
            imported: true,
            last: head,
        })
    }

    pub(crate) async fn stage_batch(
        self: &Arc<Self>,
        tx: &mut Transaction<'_, MySql>,
        events: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<Pending, LedgerError> {
        self.admit(&events, &claims).await?;
        let claims = self.checked_claims(self.numbered(claims, at))?;
        let members = self.checked_members(members)?;
        let head = self.rows()?.head_in(tx).await.map_err(refused)?;
        let batch = Self::seal(head, &events, &claims, &members, at, None)?;
        let staged = self
            .rows()?
            .stage(tx, Position(head), &batch)
            .await
            .map_err(refused)?;
        Ok(Pending {
            seam: Arc::clone(self),
            staged,
            claims_from: batch.range().first.0 + events.len() as u64,
            events,
            claims,
            members,
            imported: false,
            last: batch.range().last,
        })
    }

    /// **What a batch must pass before it is sealed**, whichever way it commits: the
    /// seam is settled from the log, the ledgers can apply the events, and the claims
    /// state is current and holds a completed import.
    async fn admit(
        &self,
        events: &[LedgerEvent],
        claims: &[Event<ClaimEvent>],
    ) -> Result<(), LedgerError> {
        if self.lock("admit_behind").0.behind {
            self.catch_up().await?;
        }
        // **A batch the state cannot apply never reaches the log.** Boot replays
        // the log and nothing takes an event back out of it.
        self.lock("admit_check")
            .0
            .projection
            .ledger
            .check(events)
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        // **A write that carries claims is prepared against the claims state, so it
        // is refused while that state is behind the log**: an event built on what
        // the log has moved past would be wrong. A write of the ledgers alone does
        // not need it and goes on.
        if !claims.is_empty() {
            self.settle_claims().await?;
            // **The import is known from its event as well as its batch id**: a state
            // that did not replay the batch still holds the event.
            let imported = {
                let (held, _hold) = self.lock("admit_import");
                held.claims_import || held.projection.claims.import_completed()
            };
            if !imported {
                return Err(LedgerError::Refused(
                    "the log holds no completed claims import, so no claims event is staged".into(),
                ));
            }
        }
        Ok(())
    }

    fn checked_claims(
        &self,
        claims: Vec<Event<ClaimEvent>>,
    ) -> Result<Vec<Event<ClaimEvent>>, LedgerError> {
        let claims: Vec<Event<ClaimEvent>> = claims
            .iter()
            .map(|event| {
                crate::claims_log::codec::decode(&crate::claims_log::codec::encode(event))
                    .map_err(|error| LedgerError::Refused(error.to_string()))
            })
            .collect::<Result<_, _>>()?;
        self.lock("claims_check")
            .0
            .projection
            .claims
            .check(&claims)
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        Ok(claims)
    }
    fn checked_members(&self, members: Vec<Member>) -> Result<Vec<Member>, LedgerError> {
        self.lock("members_check")
            .0
            .projection
            .check_members(&members)
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        Ok(members)
    }

    fn seal(
        head: u64,
        events: &[LedgerEvent],
        claims: &[Event<ClaimEvent>],
        families: &[Member],
        at: Timestamp,
        import: Option<usize>,
    ) -> Result<SealedBatch, LedgerError> {
        let members: Vec<Vec<u8>> = events
            .iter()
            .map(|event| Ok(codec::encode(event)))
            .chain(
                claims
                    .iter()
                    .map(|event| Ok(crate::claims_log::codec::encode(event))),
            )
            .chain(families.iter().map(crate::family_codec::encode_member))
            .collect::<Result<_, _>>()
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        let identity = jojobot_domain::request::digest_of(&format!(
            "{head}:{}",
            members
                .iter()
                .map(|member| String::from_utf8_lossy(member).into_owned())
                .collect::<Vec<_>>()
                .join("\n")
        ));
        SealedBatch::seal(
            BatchId(match import {
                Some(index) => format!("{CLAIMS_IMPORT_PREFIX}{head}:{index}"),
                None => format!("ledger:{identity}"),
            }),
            Position(head),
            at,
            REPRESENTATION_VERSION,
            members,
        )
        .map_err(refused)
    }

    /// **The batch with the generation of each bot request it changes**, written
    /// under the record that touched the request. This is the one place the
    /// number is made, for every writer: the batch is complete here and not yet
    /// applied, so the State still holds the spec as it was. A caller never sends
    /// the number.
    fn numbered(
        &self,
        mut claims: Vec<Event<ClaimEvent>>,
        at: Timestamp,
    ) -> Vec<Event<ClaimEvent>> {
        let Some(envelope) = claims.first().cloned() else {
            return claims;
        };
        let (held, _hold) = self.lock("number_claims");
        let payloads: Vec<ClaimEvent> = claims.iter().map(|event| event.payload.clone()).collect();
        let declared = held.projection.claims.declared_types();
        // **The day is the server's moment of the batch**, never the wall clock.
        let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();
        for payload in held.projection.claims.generation_events(
            &payloads,
            &declared,
            day,
            jojobot_domain::log::claims::job::fresh_record,
        ) {
            let mut event = envelope.clone();
            event.payload = payload;
            claims.push(event);
        }
        claims
    }

    /// Append `events` as a batch of their own, in a transaction of their own.
    #[cfg(test)]
    pub(crate) async fn append_event_batch(
        self: &Arc<Self>,
        pool: &sql::Pool,
        events: Vec<LedgerEvent>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        let mut tx = pool
            .writer()
            .begin()
            .await
            .map_err(|e| LedgerError::Store(sql::why(&e)))?;
        let pending = self.stage(&mut tx, events, at).await?;
        match sql::commit(tx).await {
            Ok(()) => {
                pending.committed();
                Ok(())
            }
            Err(error) => {
                pending.unknown();
                // **The error goes through the writer's own classification**, which
                // marks the native connection uncertain: the job then closes it at a
                // terminal boundary before any read of the tail, as for every other
                // commit of this writer.
                Err(sql::store_error::<LedgerError>(error))
            }
        }
    }

    /// Bring the held state up to the log when a commit's outcome was not known.
    pub(crate) async fn settle(&self) -> Result<(), LedgerError> {
        if self.lock("settle").0.behind {
            self.catch_up().await?;
        }
        Ok(())
    }

    pub(crate) fn behind(&self) -> bool {
        self.lock("behind").0.behind
    }

    pub(crate) async fn appended(
        &self,
        range: jojobot_domain::log::Range,
    ) -> Result<SealedBatch, jojobot_domain::log::LogError> {
        let batches = self.store.read_from(Position(range.first.0 - 1), 1).await?;
        batches
            .into_iter()
            .find(|batch| batch.range() == range)
            .ok_or_else(|| {
                jojobot_domain::log::LogError::Store("the published batch could not be read".into())
            })
    }

    /// **Whether the claims state is behind the log** because a claims member could
    /// not be read. Only the cases ask.
    #[cfg(test)]
    pub(crate) fn claims_behind(&self) -> bool {
        self.lock("claims_behind").0.claims_unreadable.is_some()
    }

    /// **Bring the claims state up to the log again** when it stopped behind it.
    /// The member that stopped it is read once more with the kinds the process
    /// holds now, and then the batches after it; nothing is applied from a batch
    /// that still cannot be read, and the error says why the state is behind.
    pub(crate) async fn settle_claims(&self) -> Result<(), LedgerError> {
        if self.lock("claims_settle").0.claims_unreadable.is_none() {
            return Ok(());
        }
        loop {
            let from = self.lock("claims_settle_cursor").0.claims_applied;
            let batches = self
                .store
                .read_from(from, READ_BOUND)
                .await
                .map_err(refused)?;
            if batches.is_empty() {
                self.lock_mut("claims_settle_finish").0.claims_unreadable = None;
                return Ok(());
            }
            let (mut held, _hold) = self.lock_mut("claims_settle_apply");
            for batch in &batches {
                if is_claims_import(batch) {
                    held.claims_import = true;
                }
                let mut claims = Vec::new();
                for (index, member) in batch.members().iter().enumerate() {
                    // Only the claims family's members: the ledgers have read these
                    // batches already.
                    match crate::claims_log::codec::decode_own(member) {
                        Ok(Some(claim)) => {
                            claims.push((Position(batch.range().first.0 + index as u64), claim))
                        }
                        Ok(None) => {}
                        Err(error) => {
                            let why = format!("the claims state is behind the log: {error}");
                            held.claims_unreadable = Some(why.clone());
                            return Err(LedgerError::Store(why));
                        }
                    }
                }
                for (position, claim) in &claims {
                    crate::claims_log::apply(
                        Arc::make_mut(&mut held.projection.claims),
                        claim,
                        *position,
                    );
                }
                held.claims_applied = batch.range().last;
            }
        }
    }

    /// Read the held state.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.lock("ledger_read").0.projection.ledger)
    }

    pub(crate) fn lend_families(&self, read: &mut dyn FnMut(&Projection, Position)) -> bool {
        let (held, _hold) = self.lock("family_lend");
        if held.replay_required || held.claims_unreadable.is_some() || !held.claims_import {
            return false;
        }
        read(&held.projection, held.applied);
        true
    }

    /// **Lend the claims state to a served read, at its last applied batch**, while
    /// the seam is behind as well: a commit whose outcome was not known may have
    /// left the State without the write, and a read then answers with the document
    /// from before it rather than crossing the rail into the store. `false` runs
    /// nothing: not before the import is in the log, and not while a claims member
    /// cannot be read, which leaves the State short.
    pub(crate) fn read_claims_served(
        &self,
        read: &mut dyn FnMut(&jojobot_domain::log::claims::State),
    ) -> bool {
        let (held, _hold) = self.lock("served_read");
        if held.replay_required || held.claims_unreadable.is_some() || !held.claims_import {
            return false;
        }
        read(&held.projection.claims);
        true
    }

    /// Read the held claims state. The startup passes plan what they append over it, and
    /// the test support reads it here too.
    pub(crate) fn read_claims<T>(
        &self,
        read: impl FnOnce(&jojobot_domain::log::claims::State) -> T,
    ) -> T {
        read(&self.lock("import_plan").0.projection.claims)
    }
}

fn is_claims_import(batch: &SealedBatch) -> bool {
    batch.header().batch_id.0.starts_with(CLAIMS_IMPORT_PREFIX)
}
