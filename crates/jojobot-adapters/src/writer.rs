//! One owner of prepare, commit and publication across the serving rails.

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};

use futures_util::FutureExt;
use jojobot_domain::request::context::Context;
use tokio::sync::{mpsc, oneshot};
use tracing::Instrument;

mod fence;
pub(crate) use fence::LOCK_HELD;
pub mod publish;
// A write that spends a request id in its own SQL transaction is a test's only.
#[cfg(test)]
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

/// Time admitted jobs wait before execution, without caller-controlled labels.
pub static QUEUE_WAIT_SECONDS: LazyLock<prometheus_client::metrics::histogram::Histogram> =
    LazyLock::new(|| {
        prometheus_client::metrics::histogram::Histogram::new(
            prometheus_client::metrics::histogram::exponential_buckets(0.001, 2.0, 16),
        )
    });

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

tokio::task_local! {
    static CURRENT: u64;
    static OWNER: Weak<Driver>;
}

struct Driver {
    queue_wait: prometheus_client::metrics::histogram::Histogram,
    id: u64,
    /// The queue, until the last operation is in it.
    sender: OnceLock<Mutex<Option<mpsc::UnboundedSender<Job>>>>,
    sql: OnceLock<fence::Session>,
    /// The store's event log, one head for every family that appends to it.
    log: OnceLock<crate::dolt_log::DoltLog>,
    /// The request and app ledgers, opened on the first write to the store.
    seam: tokio::sync::OnceCell<Arc<crate::ledger_seam::Seam>>,
    publication: publish::Publication,
    /// What the job now running still has to do once its caller has the answer.
    after_answer: Mutex<Vec<Pin<Box<dyn Future<Output = ()> + Send>>>>,
    subscriber_panics: AtomicU64,
    #[cfg(any(test, feature = "testing"))]
    coverage_behind: std::sync::atomic::AtomicBool,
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
            queue_wait: QUEUE_WAIT_SECONDS.clone(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            sender: OnceLock::new(),
            sql: OnceLock::new(),
            log: OnceLock::new(),
            seam: tokio::sync::OnceCell::new(),
            publication: publish::Publication::default(),
            after_answer: Mutex::new(Vec::new()),
            subscriber_panics: AtomicU64::new(0),
            #[cfg(any(test, feature = "testing"))]
            coverage_behind: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            contended: tokio::sync::Notify::new(),
            #[cfg(any(test, feature = "testing"))]
            submitted: AtomicU64::new(0),
        }))
    }
}

impl Writer {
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

    /// **End the native connection and hold its lock**, on a connection of its own: what the old
    /// one sent has committed by then, or never will. None when there is no native connection
    /// to end. Close the answer to let the next write take the lock.
    pub(crate) async fn fence(&self) -> Option<Result<sqlx::MySqlConnection, sqlx::Error>> {
        let fenced = self.0.sql.get()?.recover(self).await;
        sql::handled();
        Some(fenced)
    }

    /// **Whether a commit of unknown outcome may have left the State behind the log.** A read
    /// then answers from before that commit, until the writer's own job settles it.
    pub(crate) fn behind(&self) -> bool {
        #[cfg(any(test, feature = "testing"))]
        if self.0.coverage_behind.load(Ordering::SeqCst) {
            return true;
        }
        self.seam().is_some_and(|seam| seam.behind())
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
    pub fn family_port(&self) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        Arc::new(self.clone())
    }

    /// The request ledger shares this writer's State and queue.
    pub fn requests(&self, clock: jojobot_domain::clock::Clock) -> jojobot_domain::request::Ledger {
        jojobot_domain::request::Ledger::over_log(self.family_port(), clock)
            .serialised_by(self.serial())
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
        self.submit(Box::pin(work), false).await
    }

    /// Queue `work`, and close admission behind it when it is the `last`.
    async fn submit<T: Send + 'static>(
        &self,
        work: Pin<Box<impl Future<Output = T> + Send + 'static>>,
        last: bool,
    ) -> T {
        if self.inside() {
            return work.await;
        }
        let submitted = std::time::Instant::now();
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
            Mutex::new(Some(sender))
        });
        let context = Context::capture();
        let span = tracing::Span::current();
        let (answer, waiting) = oneshot::channel();
        let owner = self.clone();
        #[cfg(any(test, feature = "testing"))]
        self.0.submitted.fetch_add(1, Ordering::SeqCst);
        let job: Job = Box::pin(async move {
            owner
                .0
                .queue_wait
                .observe(submitted.elapsed().as_secs_f64());
            let result = sql::job(&owner, context.run(work))
                .instrument(span.clone())
                .await;
            // **A write of unknown outcome is settled here**, in its own job and before
            // its caller has the answer, so no read and no later write meets a State
            // that is behind the log. When the log cannot be read the seam stays behind
            // and the next use settles it, as before.
            if let Some(seam) = owner.seam()
                && seam.behind()
                && let Err(error) = seam.settle().await
            {
                tracing::warn!(%error, "a write of unknown outcome is not settled yet");
            }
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
            let accepted = admission.as_ref().map(|sender| sender.send(job));
            // Closing admission and queueing the last operation share this lock,
            // so no write can land behind the snapshot.
            if last {
                admission.take();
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
        self.submit(Box::pin(work), true).await
    }
}

#[cfg(test)]
pub(crate) mod test_only;

#[cfg(any(test, feature = "testing"))]
pub(crate) mod gated;
