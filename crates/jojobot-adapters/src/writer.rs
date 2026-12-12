//! One owner of prepare, commit and publication across the serving rails.

use std::collections::BTreeSet;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use futures_util::FutureExt;
use jojobot_domain::request::context::Context;
use tokio::sync::{mpsc, oneshot};
use tracing::Instrument;

pub mod counts;
mod fence;
pub(crate) use fence::LOCK_HELD;
pub mod publish;
pub(crate) mod recovery;
// A write that spends a request id in its own SQL transaction is a test's only.
#[cfg(any(test, feature = "testing"))]
pub(crate) mod requests;
pub(crate) mod sql;

#[cfg(test)]
mod fence_tests;

#[cfg(test)]
mod definite_error_tests;

#[cfg(test)]
mod publish_tests;

#[cfg(test)]
mod serial_tests;

/// Recovery attempts and their publication results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoveryCounts {
    pub attempted: u64,
    pub recovered: u64,
    pub failed: u64,
    pub reload_micros: u64,
}

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

struct Admission {
    sender: Option<mpsc::UnboundedSender<Job>>,
    closed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Submission {
    Write,
    FinalCounts,
    Finish,
}

// Ports borrow their arguments; an accepted write must own them after the caller
// stops waiting. A nested rail already runs in this same owner.
macro_rules! owned {
    ($port:expr, $this:ident, [$($name:ident = $value:expr),* $(,)?], $operation:expr) => {
        if !$port.writer.inside() {
            let $this = $port.clone();
            $(let $name = $value;)*
            return $port.writer.run(async move { $operation }).await;
        }
    };
}
pub(crate) use owned;

tokio::task_local! {
    static CURRENT: u64;
    static OWNER: Weak<Driver>;
}

struct Driver {
    counts: counts::Buffer,
    id: u64,
    sender: OnceLock<Mutex<Admission>>,
    sql: OnceLock<fence::Session>,
    /// The store's event log, one head for every family that appends to it.
    log: OnceLock<crate::dolt_log::DoltLog>,
    /// The request and app ledgers, opened on the first write to the store.
    seam: tokio::sync::OnceCell<Arc<crate::ledger_seam::Seam>>,
    uncertain: Mutex<BTreeSet<&'static str>>,
    publication: publish::Publication,
    /// What the job now running still has to do once its caller has the answer.
    after_answer: Mutex<Vec<Pin<Box<dyn Future<Output = ()> + Send>>>>,
    attempted: AtomicU64,
    recovered: AtomicU64,
    failed: AtomicU64,
    reload_micros: AtomicU64,
    subscriber_panics: AtomicU64,
    #[cfg(test)]
    contended: tokio::sync::Notify,
    #[cfg(any(test, feature = "testing"))]
    submitted: AtomicU64,
}

/// Clones submit to the same task. The serving process shares this owner across
/// its rails; dropping an answer never drops an accepted write.
#[derive(Clone)]
pub struct Writer(Arc<Driver>);

impl Default for Writer {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(Arc::new(Driver {
            counts: counts::Buffer::default(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            sender: OnceLock::new(),
            sql: OnceLock::new(),
            log: OnceLock::new(),
            seam: tokio::sync::OnceCell::new(),
            uncertain: Mutex::new(BTreeSet::new()),
            publication: publish::Publication::default(),
            after_answer: Mutex::new(Vec::new()),
            attempted: AtomicU64::new(0),
            recovered: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            reload_micros: AtomicU64::new(0),
            subscriber_panics: AtomicU64::new(0),
            #[cfg(test)]
            contended: tokio::sync::Notify::new(),
            #[cfg(any(test, feature = "testing"))]
            submitted: AtomicU64::new(0),
        }))
    }
}

impl Writer {
    /// Accounting shares this owner without adding one queued job per call.
    pub fn counts(&self) -> counts::Handle {
        counts::Handle::new(self.clone())
    }

    #[cfg(test)]
    pub(crate) async fn fence_contended(&self) {
        self.0.contended.notified().await;
    }

    /// A probe that does not keep the owner alive: it says whether some writer
    /// clone, and so the queue, still exists.
    #[cfg(test)]
    pub(crate) fn alive_probe(&self) -> impl Fn() -> bool + use<> {
        let weak = Arc::downgrade(&self.0);
        move || weak.strong_count() > 0
    }

    #[cfg(test)]
    pub(crate) fn has_native_connection(&self) -> bool {
        self.0.sql.get().is_some()
    }

    /// Read every change this writer publishes, after the State holds it, for as
    /// long as the caller keeps the subscriber alive. **The publication never
    /// owns a subscriber:** one that holds this writer would close a cycle back
    /// to it, and the instance could not release its writer.
    pub fn subscribe_borrowed(&self, subscriber: Weak<dyn publish::Subscriber>) {
        self.0.publication.subscribe_borrowed(subscriber);
    }

    /// Record a change the State just applied. The writer delivers it once,
    /// when the write that made it has finished.
    pub(crate) fn publish(&self, change: publish::Change) {
        self.0.publication.record(change);
    }

    #[cfg(test)]
    pub(crate) fn hold_publication(&self) -> std::sync::MutexGuard<'_, Vec<publish::Change>> {
        self.0.publication.pending.lock().expect("pending lock")
    }

    /// Put a rail in the state a commit of unknown outcome leaves it in, for a case
    /// that reads while the recovery has not run.
    #[cfg(any(test, feature = "testing"))]
    pub fn mark_uncertain(&self, rail: &'static str) {
        self.0
            .uncertain
            .lock()
            .expect("uncertainty lock")
            .insert(rail);
    }

    /// Take a rail out of that state, as the recovery does, for a case that stages it.
    #[cfg(any(test, feature = "testing"))]
    pub fn clear_uncertain(&self, rail: &'static str) {
        self.0
            .uncertain
            .lock()
            .expect("uncertainty lock")
            .remove(rail);
    }

    pub(crate) fn rail_uncertain(&self, rail: &str) -> bool {
        self.0
            .uncertain
            .lock()
            .expect("uncertainty lock")
            .contains(rail)
    }

    /// **The event log of this writer's store.** One head serves every family
    /// that appends: a second handle on the same table would hold a head the
    /// first one moved past, and refuse each of its own writes as a conflict.
    pub(crate) fn shared_log(&self, pool: &sqlx::MySqlPool) -> crate::dolt_log::DoltLog {
        self.0
            .log
            .get_or_init(|| crate::dolt_log::DoltLog::unread(pool.clone()))
            .clone()
    }

    /// The ledgers, when they are open. A covered commit that finds none fails.
    pub(crate) fn seam(&self) -> Option<Arc<crate::ledger_seam::Seam>> {
        self.0.seam.get().cloned()
    }

    /// Read the committed batch a publication names, after its State has applied.
    pub(crate) async fn appended(
        &self,
        range: jojobot_domain::log::Range,
    ) -> Result<jojobot_domain::log::SealedBatch, jojobot_domain::log::LogError> {
        let seam = self.seam().ok_or_else(|| {
            jojobot_domain::log::LogError::Store("the event log is not open".into())
        })?;
        seam.appended(range).await
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn hold_seam(&self, seam: Arc<crate::ledger_seam::Seam>) {
        assert!(self.0.seam.set(seam).is_ok(), "the writer holds one seam");
    }

    /// **What a handle over the log runs its verbs in**: each verb enters this writer's
    /// queue with an owned copy of its call, so its settle, its decision and its append
    /// are one step of the one writer and a second verb sees the first. The queue carries
    /// the task-local context of the caller (the request, the job) into the work.
    pub fn serial(&self) -> jojobot_domain::log::claims::Serial {
        let writer = self.clone();
        Arc::new(move |work| {
            let writer = writer.clone();
            Box::pin(async move { writer.run(work).await })
        })
    }

    /// **The port a handle over the log commits through**: this writer's ledgers, found
    /// at the call because they open on the writer's first job.
    pub fn write_port(&self) -> Arc<dyn jojobot_domain::log::claims::WritePort> {
        Arc::new(crate::ledger_seam::WriterPort(self.clone()))
    }

    /// The same writer and projection for every family on the shared codec.
    pub fn family_port(&self) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        Arc::new(crate::ledger_seam::WriterPort(self.clone()))
    }

    /// The request ledger shares this writer's State and queue.
    pub fn requests(&self, clock: jojobot_domain::clock::Clock) -> jojobot_domain::request::Ledger {
        jojobot_domain::request::Ledger::over_log(self.write_port(), clock)
            .serialised_by(self.serial())
    }

    /// **The claims State the ledgers hold, lent to a reader**, once they are open.
    /// A store that serves through this writer lends no State of its own.
    ///
    /// ⚠️ **A lend holds the ledgers' lock for as long as the reader runs**, which is
    /// the time every write waits. A reader must be short.
    pub fn claims_lender(&self) -> Option<Arc<dyn jojobot_domain::log::claims::ClaimsLender>> {
        self.seam()
            .map(|seam| seam as Arc<dyn jojobot_domain::log::claims::ClaimsLender>)
    }

    /// **Open the ledgers over the store on the first call and hand them back.**
    /// It runs as a job of this writer and before any transaction of the caller
    /// begins: the writer holds one connection, so the open (a replay, and the
    /// import of the old tables into a log that holds no ledger event) cannot
    /// run beside a transaction that has taken it.
    pub(crate) async fn ensure_seam(
        &self,
        pool: &sql::Pool,
    ) -> Result<Arc<crate::ledger_seam::Seam>, crate::ledger_log::LedgerError> {
        self.0
            .seam
            .get_or_try_init(|| crate::ledger_seam::Seam::open(self, pool))
            .await
            .cloned()
    }

    /// **Open the ledgers over the store now**, as the first job of the writer would
    /// have. The claims State answers nothing until they are open, and every read of
    /// a fold goes to the store until it does, so the boot opens them before it
    /// fills anything. The database holds the claims import before this runs.
    pub async fn open_ledgers(
        &self,
        pool: &sqlx::MySqlPool,
    ) -> Result<(), crate::ledger_log::LedgerError> {
        let (opener, pool) = (self.clone(), sql::Pool::from(pool.clone()));
        self.run(async move { opener.ensure_seam(&pool).await.map(|_| ()) })
            .await
    }

    pub(crate) fn current() -> Option<Self> {
        OWNER.try_with(Weak::upgrade).ok().flatten().map(Self)
    }

    /// Exceptional reloads of serving rails.
    pub fn recovery_counts(&self) -> RecoveryCounts {
        RecoveryCounts {
            attempted: self.0.attempted.load(Ordering::SeqCst),
            recovered: self.0.recovered.load(Ordering::SeqCst),
            failed: self.0.failed.load(Ordering::SeqCst),
            reload_micros: self.0.reload_micros.load(Ordering::SeqCst),
        }
    }

    /// How many times a subscriber panicked while told of a committed write.
    pub fn subscriber_panics(&self) -> u64 {
        self.0.subscriber_panics.load(Ordering::SeqCst)
    }

    /// A nested call shares the current write rather than queueing behind it.
    pub(crate) fn inside(&self) -> bool {
        CURRENT.try_with(|id| *id == self.0.id).unwrap_or(false)
    }

    /// Open the owner lazily so port assembly needs no executor. The queue owns
    /// the complete operation, including publication after commit.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        if self.inside() {
            return work.await;
        }
        // **The work is boxed once, here, at the job's submission.** In a debug build
        // the work of a write is a large future, and the job built below would hold
        // a second copy of it on the stack of the thread that polls the caller. The
        // box leaves the job holding a pointer.
        self.submit(Box::pin(work), Submission::Write).await
    }

    /// Close normal admission when the final counts job is queued. Keep the
    /// queue for a failed seal's retry and the store's final operation.
    async fn close_and_run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        self.submit(Box::pin(work), Submission::FinalCounts).await
    }

    async fn submit<T: Send + 'static>(
        &self,
        work: Pin<Box<impl Future<Output = T> + Send + 'static>>,
        kind: Submission,
    ) -> T {
        if self.inside() {
            return work.await;
        }
        let sender = self.0.sender.get_or_init(|| {
            let (sender, mut jobs) = mpsc::unbounded_channel::<Job>();
            let id = self.0.id;
            let owner = Arc::downgrade(&self.0);
            tokio::spawn(CURRENT.scope(
                id,
                OWNER.scope(owner, async move {
                    while let Some(job) = jobs.recv().await {
                        // A job that panics fails its own caller (its answer
                        // channel drops) and must not end the queue for every
                        // later write on every rail.
                        if AssertUnwindSafe(job).catch_unwind().await.is_err() {
                            tracing::error!("a write panicked; the writer keeps serving");
                        }
                    }
                }),
            ));
            Mutex::new(Admission {
                sender: Some(sender),
                closed: false,
            })
        });
        let context = Context::capture();
        let span = tracing::Span::current();
        let (answer, waiting) = oneshot::channel();
        let owner = self.clone();
        #[cfg(any(test, feature = "testing"))]
        self.0.submitted.fetch_add(1, Ordering::SeqCst);
        let job: Job = Box::pin(async move {
            let result = sql::job(&owner, context.run(work))
                .instrument(span.clone())
                .await;
            // After the State holds the write and before the next write
            // starts. The job owns this step, so a caller that stopped
            // waiting cannot lose it.
            let panicked = owner.0.publication.deliver().await;
            owner
                .0
                .subscriber_panics
                .fetch_add(panicked, Ordering::SeqCst);
            let _ = answer.send(result);
            let due = std::mem::take(&mut *owner.0.after_answer.lock().expect("after answer lock"));
            for work in due {
                sql::job(&owner, work).instrument(span.clone()).await;
            }
        });
        let accepted = {
            let mut admission = sender.lock().expect("writer admission lock");
            let accepted = if admission.closed && kind == Submission::Write {
                None
            } else {
                admission.sender.as_ref().map(|sender| sender.send(job))
            };
            // Closing admission and enqueueing the drain share this lock, so
            // no normal write can land behind the counts or the snapshot.
            if kind != Submission::Write {
                admission.closed = true;
            }
            if kind == Submission::Finish {
                admission.sender.take();
            }
            accepted
        };
        accepted
            .expect("the writer stopped accepting writes")
            .unwrap_or_else(|_| panic!("the writer task stopped before accepting its write"));
        waiting
            .await
            .expect("the writer task stopped during a write")
    }

    /// **Run `work` inside the job now running, after its caller has the answer.** The job
    /// does not end until `work` has run, so no later write starts before it, and closing
    /// admission cannot drop it. Call it from inside a job.
    pub(crate) fn after_answer(&self, work: impl Future<Output = ()> + Send + 'static) {
        self.0
            .after_answer
            .lock()
            .expect("after answer lock")
            .push(Box::pin(work));
    }

    /// Wait for accepted writes before stopping their store.
    pub async fn drain(&self) {
        self.run(async {}).await;
    }

    /// Close admission and run the last operation after every accepted write.
    pub async fn finish<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        self.submit(Box::pin(work), Submission::Finish).await
    }

    /// Run one operation as the writer's job, as the served surface runs a verb, for
    /// a fixture that stands outside this crate.
    #[cfg(any(test, feature = "testing"))]
    pub async fn run_as_a_job<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        self.run(work).await
    }

    /// Let a fixture observe queue admission without a timer.
    #[cfg(any(test, feature = "testing"))]
    pub fn submitted_jobs(&self) -> u64 {
        self.0.submitted.load(Ordering::SeqCst)
    }
}
