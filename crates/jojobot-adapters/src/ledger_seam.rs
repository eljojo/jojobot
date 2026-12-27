//! **The one holder of the State a process serves, and the one place a write commits.**
//! Every family's write appends one batch to the event log through [`Seam::submit_members`]
//! and the batch is then applied to the State held here, which answers every read (decision
//! log 292). A boot restores the State from the log (see [`Seam::open`]).
//!
//! **The seam belongs to the writer** (see [`Writer::ensure_seam`]), and a handle over the
//! log reaches it through the writer's port (see [`Writer::family_port`]). A write that finds
//! no seam fails.
//!
//! **No tail read on the write path.** The log's head is the position the State applied
//! through. After a commit whose outcome is not known, the State is `behind`: the next use
//! replays the log from that position, which settles the unknown batch before anything is
//! built on the State.

use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Instant;

use jiff::Timestamp;
use jojobot_domain::log::claims::ClaimEvent;
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::projection::{FamilyView, Member, State as Projection};
use jojobot_domain::log::sessions::{Change, SessionEvent};
use jojobot_domain::log::{Append, BatchId, Event, LogStore, Position, SealedBatch};
use jojobot_domain::request::Reservation;
#[cfg(any(test, feature = "testing"))]
use jojobot_domain::request::events::LedgerEvent;
#[cfg(test)]
use jojobot_domain::request::events::State;
use jojobot_domain::session::SessionState;
use sqlx::{MySql, Transaction};

use crate::dolt_log::{DoltLog, Staged};
use crate::ledger_log::{LedgerError, REPRESENTATION_VERSION, refused};
use crate::replica::{READ_BOUND, Replica, StoredBatch};
use crate::writer::publish::Change as PublishedChange;
use crate::writer::{Writer, sql};

mod write_port;

#[cfg(test)]
mod capture_io_tests;

#[cfg(test)]
mod claims_tests;

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod emission_tests;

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
mod publication_cases_tests;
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
/// (see [`Seam::admit`]).
pub(crate) const CLAIMS_IMPORT_PREFIX: &str = "claims-import:";

/// **The seams whose State lock this thread holds.** `std`'s lock admits no new reader while
/// a writer waits, so a thread that asks again while it holds the lock waits for the writer,
/// and the writer waits for it, for ever. It needs a write to arrive between the two takes,
/// so a release build shows it rarely. A debug build refuses the second take every time.
#[cfg(debug_assertions)]
mod held_here {
    use std::cell::RefCell;

    thread_local!(static HELD: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) });

    pub(super) struct Mark(usize);

    impl Mark {
        pub(super) fn take(seam: usize, site: &str) -> Self {
            HELD.with_borrow_mut(|held| {
                assert!(
                    !held.contains(&seam),
                    "{site}: this thread holds the State's lock and asked for it again"
                );
                held.push(seam);
            });
            Self(seam)
        }
    }

    impl Drop for Mark {
        fn drop(&mut self) {
            HELD.with_borrow_mut(|held| {
                if let Some(at) = held.iter().rposition(|seam| *seam == self.0) {
                    held.remove(at);
                }
            });
        }
    }
}

struct HoldTimer(Instant, prometheus_client::metrics::histogram::Histogram);

impl Drop for HoldTimer {
    fn drop(&mut self) {
        self.1.observe(self.0.elapsed().as_secs_f64());
    }
}

#[cfg(debug_assertions)]
type Mark = held_here::Mark;
#[cfg(not(debug_assertions))]
type Mark = ();

/// What a take of the lock keeps until it ends.
struct Held(#[allow(dead_code)] HoldTimer, #[allow(dead_code)] Mark);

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

#[cfg(test)]
type WhileEncoding = Box<dyn Fn(&Seam) + Send + Sync>;

pub(crate) struct Seam {
    /// **The log, as the port every store of it answers**: the boot, the catch-up and a
    /// write's append go through it. Over the rows it is the [`DoltLog`]; over any other
    /// store of the log (the in-memory log of a case) it is that store.
    store: Arc<dyn LogStore>,
    /// **The rows' own log**, for the claims import, which stages its batches inside one SQL
    /// transaction. None over a store that has no rows.
    rows: Option<DoltLog>,
    /// **The store whose history marks where a session starts and ends.** None over a
    /// store of the log that keeps no history.
    marks: Option<sql::Pool>,
    /// Where a case sends the marks instead, so that a mark can fail while writes land.
    #[cfg(test)]
    pub(crate) marks_to: std::sync::OnceLock<sql::Pool>,
    held: RwLock<Replica>,
    /// What the boot that opened the seam did. The snapshots count coverage from it,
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
    batch: StoredBatch,
}

impl Pending {
    pub(crate) fn committed(self) {
        self.staged.committed();
        self.seam.applied_commit(self.batch);
    }

    pub(crate) fn unknown(self) {
        self.staged.unknown();
        self.seam.lock_mut("staged_unknown").0.behind = true;
    }
}

impl Seam {
    fn lock(&self, site: &'static str) -> (RwLockReadGuard<'_, Replica>, Held) {
        let mark = self.mark(site);
        let (guard, timer) = measured(site, || {
            self.held.read().expect("the ledger state is not poisoned")
        });
        (guard, Held(timer, mark))
    }

    fn lock_mut(&self, site: &'static str) -> (RwLockWriteGuard<'_, Replica>, Held) {
        let mark = self.mark(site);
        let (guard, timer) = measured(site, || {
            self.held.write().expect("the ledger state is not poisoned")
        });
        (guard, Held(timer, mark))
    }

    #[cfg(debug_assertions)]
    fn mark(&self, site: &'static str) -> held_here::Mark {
        held_here::Mark::take(std::ptr::from_ref(self) as usize, site)
    }

    #[cfg(not(debug_assertions))]
    fn mark(&self, _site: &'static str) {}

    /// The rows' own log, for a write that stages in a transaction.
    pub(super) fn rows(&self) -> Result<&DoltLog, LedgerError> {
        self.rows.as_ref().ok_or_else(|| {
            LedgerError::Refused("this seam has no rows to stage a transaction in".into())
        })
    }

    /// **Apply a batch the log acknowledged to the held State.** The one place a
    /// committed write reaches the State, for a batch staged in a transaction and a
    /// batch appended through the port alike.
    fn applied_commit(&self, batch: StoredBatch) -> Arc<StoredBatch> {
        let batch = Arc::new(batch);
        let (mut held, hold) = self.lock_mut("apply");
        if let Err(error) = held.apply(&batch) {
            // The events were built from this State, so this does not happen; the log
            // holds them and a restart replays them the same way.
            tracing::error!(%error, "a committed batch could not be applied");
            held.replay_required = true;
            held.behind = true;
            return batch;
        }
        if batch
            .members
            .iter()
            .any(|(_, member)| matches!(member, Member::Claims(_)))
        {
            held.refresh_working_on_writers();
        }
        drop((held, hold));
        if let Some(writer) = Writer::current() {
            writer.publish(PublishedChange::Appended(batch.clone()));
        }
        batch
    }

    /// **Mark in the store's own history where the sessions of a committed batch start or
    /// end** (rule 197). The job that commits the batch answers its caller and then makes
    /// the mark. The next job starts after the mark, so no later write is in it, and a call
    /// that has more to write after the boundary waits for it. A mark that fails only logs.
    /// Only a live write comes here, so the sessions an import brings in mark nothing. A
    /// commit whose outcome the store could not say is not marked.
    fn mark_sessions<'a>(&self, members: impl IntoIterator<Item = &'a Member>) {
        let (Some(pool), Some(writer)) = (self.marks.clone(), Writer::current()) else {
            return;
        };
        let boundaries: Vec<String> = {
            let (held, _hold) = self.lock("session_mark");
            members
                .into_iter()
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

    /// **Commit a write that spends the id of its call**, in the same batch. The ledger
    /// event is built here, at seal time, by [`events::spend`](jojobot_domain::request::events::spend)
    /// over the State the batch is sealed on. A commit spends the id for the
    /// call; a commit whose outcome is not known leaves the id unspent for this call and
    /// the seam behind, so the next call settles from the log first and a resend finds
    /// the id and answers as a repeat; any other failure hands the id back.
    pub(crate) async fn submit_members(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<(), LedgerError> {
        let outcome = self.append(receipt.as_ref(), members, at).await;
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

    async fn append(
        &self,
        receipt: Option<&(Reservation, String)>,
        members: Vec<Member>,
        at: Timestamp,
    ) -> Result<Option<jojobot_domain::request::events::RequestKey>, LedgerError> {
        let mut members = self.admit(members, at).await?;
        let mut key = None;
        if let Some((reservation, landed)) = receipt {
            let spent =
                self.spend_id(reservation, landed.clone(), at)
                    .map_err(|error| match error {
                        // The id is spent, or a batch another family sealed spent it: the
                        // write was not committed, and sending it again finds the id.
                        jojobot_domain::request::events::NotSpent::Spent => LedgerError::Conflict,
                        other => LedgerError::Refused(other.to_string()),
                    })?;
            // The event that spends the id stands after the ledger events the batch opens with.
            let spend_at = members
                .iter()
                .take_while(|member| matches!(member, Member::Ledger(_)))
                .count();
            members.insert(spend_at, Member::Ledger(spent.event));
            key = Some(spent.key);
        }
        self.lock("commit_check")
            .0
            .projection
            .check_members(
                members
                    .iter()
                    .filter(|member| matches!(member, Member::Ledger(_))),
            )
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        let head = self.lock("commit_head").0.applied;
        let batch = Self::seal(head.0, &members, at, None)?;
        match self.store.append(head, &batch).await {
            Ok(Append::Committed(range)) => {
                let batch = self.applied_commit(StoredBatch::committed(range, members, false));
                self.mark_sessions(batch.members.iter().map(|(_, member)| member));
                Ok(key)
            }
            Ok(Append::DefinitelyNotCommitted) => Err(LedgerError::Store(
                "the write was not committed; send it again".into(),
            )),
            Ok(Append::Indeterminate) | Err(jojobot_domain::log::LogError::Indeterminate) => {
                self.lock_mut("commit_unknown").0.behind = true;
                Err(LedgerError::Indeterminate)
            }
            Err(jojobot_domain::log::LogError::Conflict) => {
                // Every family commits here, so a head that moved is a second writer's: the
                // State the write was decided over is no longer the State, and the caller
                // decides it again (rule 130).
                self.catch_up().await?;
                Err(LedgerError::Conflict)
            }
            Err(error) => Err(refused(error)),
        }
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
        let settled = log.settle(&mut tx).await;
        let _ = tx.rollback().await;
        settled.map_err(refused)?;
        let _starting = log.starting();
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
        let store: Arc<dyn LogStore> = Arc::new(log.clone());
        Self::assembled(store, Some(log), Some(pool.clone())).await
    }

    async fn assembled(
        store: Arc<dyn LogStore>,
        rows: Option<DoltLog>,
        marks: Option<sql::Pool>,
    ) -> Result<Arc<Self>, LedgerError> {
        let crate::log_snapshot::Boot {
            replica, report, ..
        } = Box::pin(crate::log_snapshot::boot(&*store))
            .await
            .map_err(refused)?;
        Ok(Arc::new(Self {
            store,
            rows,
            marks,
            #[cfg(test)]
            marks_to: std::sync::OnceLock::new(),
            held: RwLock::new(replica),
            boot: report,
            #[cfg(test)]
            reread: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            while_encoding: std::sync::OnceLock::new(),
        }))
    }

    /// The last position the State applied, or None while a commit of unknown outcome may
    /// have left it behind the log.
    pub(crate) fn applied(&self) -> Option<Position> {
        let (held, _hold) = self.lock("applied");
        (!held.behind).then_some(held.applied)
    }

    /// The log the seam commits to and boots from.
    pub(crate) fn store(&self) -> &Arc<dyn LogStore> {
        &self.store
    }

    /// **The State as a snapshot stores it**, and the position it is whole at.
    ///
    /// A State that may have missed a batch, or whose claims stopped at a member this build
    /// cannot read, is refused: a boot that restored it would serve claims the log has moved
    /// past.
    ///
    /// **The lock is held only to take the State's pointers**, so neither a read nor a write
    /// waits for the encode. A write that lands meanwhile copies the entries it changes.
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
            // A copy and not the pointer: a role's renewal writes into the served State
            // without a batch, and the snapshot is the State of one position.
            (Projection::clone(&held.projection), held.applied)
        };
        #[cfg(test)]
        if let Some(during) = self.while_encoding.get() {
            during(self);
        }
        let began = Instant::now();
        let blob = crate::log_snapshot::encode(&state)?;
        tracing::info!(
            encoded_bytes = blob.len(),
            encode_ms = began.elapsed().as_millis() as u64,
            "served State encoded"
        );
        Ok((blob, applied))
    }

    /// What the boot that opened the seam did.
    pub(crate) fn boot_report(&self) -> &crate::log_snapshot::BootReport {
        &self.boot
    }

    /// Apply every committed batch after the position applied through.
    pub(crate) async fn catch_up(&self) -> Result<(), LedgerError> {
        {
            let (mut held, _hold) = self.lock_mut("catch_up_reset");
            if held.replay_required {
                // A failed batch may have changed any family. Replaying its tail over
                // that partial image can apply an event twice.
                *held = Replica {
                    behind: true,
                    replay_required: true,
                    ..Replica::empty()
                };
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
            let result: Result<(), LedgerError> =
                batches.into_iter().try_for_each(|batch| {
                    #[cfg(test)]
                    self.reread
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let batch = StoredBatch::read(&batch)
                        .map_err(|error| LedgerError::Store(error.to_string()))?;
                    // Checked before any of it applies, so a batch a family refuses leaves the
                    // State as it was.
                    held.projection
                        .check_members(batch.members.iter().map(|(_, member)| member).filter(
                            |member| matches!(member, Member::Mail(_) | Member::Sessions(_)),
                        ))
                        .map_err(|error| LedgerError::Store(error.to_string()))?;
                    held.apply(&batch)
                        .map_err(|error| LedgerError::Store(error.to_string()))?;
                    if let Some(writer) = Writer::current() {
                        // No write tells what a recovered batch touched.
                        writer.publish(PublishedChange::Things {
                            touched: Vec::new(),
                            names_changed: true,
                        });
                        writer.publish(PublishedChange::Appended(Arc::new(batch)));
                    }
                    Ok(())
                });
            held.refresh_working_on_writers();
            result?;
        }
    }

    /// **Stage the first batch of a log in `tx`**: the claims events, then the events that
    /// say mail and sessions are complete. It is one batch, so a death cannot leave a new
    /// store with some of its families finished and others not.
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
        let sessions = jojobot_domain::log::sessions::prepare_import_complete(&Default::default())
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        let members = claims
            .into_iter()
            .map(Member::Claims)
            .chain([Member::Mail(finishing(MailEvent::MailImportCompleted, at))])
            .chain(
                sessions
                    .events
                    .into_iter()
                    .map(|event| Member::Sessions(finishing(event, at))),
            )
            .collect();
        let members = self.checked(members)?;
        let head = Position(self.rows()?.head_in(tx).await.map_err(refused)?);
        let batch = Self::seal(head.0, &members, at, Some(0))?;
        let staged = self
            .rows()?
            .stage(tx, head, &batch)
            .await
            .map_err(refused)?;
        let range = jojobot_domain::log::Range {
            first: Position(head.0 + 1),
            last: batch.range().last,
        };
        Ok(Pending {
            seam: Arc::clone(self),
            staged,
            batch: StoredBatch::committed(range, members, true),
        })
    }

    /// **What a batch must pass before it is sealed**, whichever way it commits: the
    /// seam is settled from the log, the claims state is current and holds a completed
    /// import when the batch carries claims, and the State can apply every member. The
    /// answer is the members to seal.
    async fn admit(&self, members: Vec<Member>, at: Timestamp) -> Result<Vec<Member>, LedgerError> {
        if self.lock("admit_behind").0.behind {
            self.catch_up().await?;
        }
        // **A write that carries claims is prepared against the claims state, so it
        // is refused while that state is behind the log**: an event built on what
        // the log has moved past would be wrong. A write of the ledgers alone does
        // not need it and goes on.
        if members
            .iter()
            .any(|member| matches!(member, Member::Claims(_)))
        {
            self.settle_claims().await?;
            if !self.lock("admit_import").0.claims_import {
                return Err(LedgerError::Refused(
                    "the log holds no completed claims import, so no claims event is staged".into(),
                ));
            }
        }
        self.checked(self.numbered(members, at))
    }

    /// **A batch the State cannot apply never reaches the log.** Boot replays the log and
    /// nothing takes an event back out of it. A claims event is taken as its stored form
    /// reads back, so one the log could not read again is refused here.
    fn checked(&self, members: Vec<Member>) -> Result<Vec<Member>, LedgerError> {
        let members = members
            .into_iter()
            .map(|member| match member {
                Member::Claims(event) => {
                    crate::claims_log::codec::decode(&crate::claims_log::codec::encode(&event))
                        .map(Member::Claims)
                        .map_err(|error| LedgerError::Refused(error.to_string()))
                }
                other => Ok(other),
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.lock("members_check")
            .0
            .projection
            .check_members(members.iter())
            .map_err(|error| LedgerError::Refused(error.to_string()))?;
        Ok(members)
    }

    fn seal(
        head: u64,
        members: &[Member],
        at: Timestamp,
        import: Option<usize>,
    ) -> Result<SealedBatch, LedgerError> {
        let members: Vec<Vec<u8>> = members
            .iter()
            .map(crate::family_codec::encode_member)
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
    fn numbered(&self, mut members: Vec<Member>, at: Timestamp) -> Vec<Member> {
        let claims = || {
            members.iter().filter_map(|member| match member {
                Member::Claims(event) => Some(event),
                _ => None,
            })
        };
        let Some(envelope) = claims().next().cloned() else {
            return members;
        };
        let payloads: Vec<ClaimEvent> = claims().map(|event| event.payload.clone()).collect();
        let (held, _hold) = self.lock("number_claims");
        let declared = held.projection.claims.declared_types();
        // **The day is the server's moment of the batch**, never the wall clock.
        let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();
        let numbers = held.projection.claims.generation_events(
            &payloads,
            &declared,
            day,
            jojobot_domain::log::claims::job::fresh_record,
        );
        // The numbers stand after the last claim, before the members of another family.
        let after = members
            .iter()
            .rposition(|member| matches!(member, Member::Claims(_)))
            .map_or(0, |last| last + 1);
        members.splice(
            after..after,
            numbers.into_iter().map(|payload| {
                Member::Claims(Event {
                    payload,
                    ..envelope.clone()
                })
            }),
        );
        members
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
            let result: Result<(), LedgerError> = batches.iter().try_for_each(|batch| {
                let batch = StoredBatch::read(batch)
                    .map_err(|error| LedgerError::Store(error.to_string()))?;
                if let Err(error) = held.apply_claims(&batch) {
                    let why = format!("the claims state is behind the log: {error}");
                    held.claims_unreadable = Some(why.clone());
                    return Err(LedgerError::Store(why));
                }
                Ok(())
            });
            held.refresh_working_on_writers();
            result?;
        }
    }

    /// **Read the held teaching State**, or `None` while the seam may be behind the log: a
    /// run whose commit is not settled would read as not taught. It needs no claims, so it
    /// is lent before the claims import and while a claims member cannot be read.
    pub(crate) fn read_teaching<T>(
        &self,
        read: impl FnOnce(&jojobot_domain::teaching::events::State) -> T,
    ) -> Option<T> {
        let (held, _hold) = self.lock("teaching_read");
        (!held.behind).then(|| read(&held.projection.teaching))
    }

    /// **The lock is held only to take the State's pointer**, so no write and no other read
    /// waits for the read that is lent it. A role's renewal writes into the State it is
    /// lent; it and every applied batch are jobs of the writer, so it lands on the State
    /// that is served.
    ///
    /// **Lend the State to a served read, at its last applied batch**, while the seam is
    /// behind as well: a commit whose outcome was not known may have left the State without
    /// the write, and a read then answers with the document from before it rather than
    /// crossing the rail into the store. `false` runs nothing: not before the import is in
    /// the log, and not while a claims member cannot be read, which leaves the State short.
    pub(crate) fn lend_families(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        let (state, applied) = {
            let (held, _hold) = self.lock("served_read");
            if !Self::answers(&held) {
                return false;
            }
            (held.projection.clone(), held.applied)
        };
        read(state.family_view(applied));
        true
    }

    /// **Lend the State as it stands**, whatever the rail says. A call passed
    /// [`Seam::answers_now`] at its entry; a state that fell behind since then is read
    /// as it is, which is one position.
    pub(crate) fn lend_now(&self, read: &mut dyn FnMut(FamilyView<'_>)) {
        let (state, applied) = {
            let (held, _hold) = self.lock("served_read");
            (held.projection.clone(), held.applied)
        };
        read(state.family_view(applied));
    }

    /// **Whether the State can answer now**: the import is in the log, no write of
    /// unknown outcome waits for a replay, and every claims member could be read.
    pub(crate) fn answers_now(&self) -> bool {
        Self::answers(&self.lock("served_read").0)
    }

    fn answers(held: &Replica) -> bool {
        !(held.replay_required || held.claims_unreadable.is_some() || !held.claims_import)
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

/// An event of a family that is complete from the first batch of its log.
fn finishing<P>(payload: P, at: Timestamp) -> Event<P> {
    Event {
        written_at: Some(at),
        ..Event::new("", 0, None, payload)
    }
}

pub(crate) fn is_claims_import(batch: &SealedBatch) -> bool {
    batch.header().batch_id.0.starts_with(CLAIMS_IMPORT_PREFIX)
}

#[cfg(test)]
pub(crate) mod test_only;

#[cfg(any(test, feature = "testing"))]
pub(crate) mod gated;
