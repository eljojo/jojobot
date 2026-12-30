//! **The one owner of the memory and of the log that keeps it.** A write is a job of one queue.
//! It is decided over the memory and applied to a copy of it; the log takes it, and the copy
//! becomes the memory. A read takes a pointer to the memory, so it waits for no write and asks no
//! store. A start builds the memory from the newest snapshot of the log and the events after it.
//!
//! **A write whose end nobody knows ends the server**, and so does a second writer's event in the
//! log: the next start reads what the log holds. Until then a read answers from the memory as it
//! was before that write.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use jiff::Timestamp;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{ClaimEvent, Reads, Writes};
use jojobot_domain::log::projection::{Keeper, Member, Memory, Work};
use jojobot_domain::log::sessions::{Change, SessionEvent};
use jojobot_domain::log::{Append, BatchId, LogError, LogStore, Position, SealedBatch};
use jojobot_domain::request::Context;
use jojobot_domain::session::SessionState;
use jojobot_domain::teaching::events::TeachingEvent as Taught;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};
use sqlx::MySqlPool;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use crate::log_snapshot;

/// The version of the stored form that a batch names.
const REPRESENTATION: u32 = 1;

/// How many events past the newest snapshot make the next one due.
pub const SNAPSHOT_EVERY: u64 = 10_000;

/// Time admitted jobs wait before execution, without caller-controlled labels.
pub static QUEUE_WAIT_SECONDS: LazyLock<Histogram> =
    LazyLock::new(|| Histogram::new(exponential_buckets(0.001, 2.0, 16)));

/// **Who is told of a committed write**, in the writer's queue, once the memory holds it. The
/// writer holds it weakly, because it can hold the writer.
pub trait Subscriber: Send + Sync {
    fn applied(&self, members: &[Member]);
}

/// Clones share one queue and one memory.
#[derive(Clone)]
pub struct Writer(Arc<Inner>);

struct Inner {
    log: Arc<dyn LogStore>,
    memory: RwLock<Arc<Memory>>,
    /// The queue, until the last job is in it.
    jobs: Mutex<Option<mpsc::UnboundedSender<Work>>>,
    subscribers: Mutex<Vec<Weak<dyn Subscriber>>>,
    /// The database whose own history marks where a session starts and ends.
    marks: Option<MySqlPool>,
    /// What the running job has to mark there once its caller has the answer.
    boundaries: Mutex<Vec<String>>,
    /// The lessons of the running job, which the memory holds and the log not yet.
    lessons: Mutex<Option<SealedBatch>>,
    /// The last event the newest snapshot holds.
    covered: Mutex<Position>,
    #[cfg(any(test, feature = "testing"))]
    queued: std::sync::atomic::AtomicUsize,
    /// Why the server has to end.
    ended: watch::Sender<Option<String>>,
}

impl Writer {
    /// **Build the memory from `log`** and start the queue of its writes.
    pub async fn open(
        log: Arc<dyn LogStore>,
        marks: Option<MySqlPool>,
    ) -> Result<Writer, LogError> {
        let (memory, covered) = Box::pin(log_snapshot::boot(&*log)).await?;
        tracing::info!(
            duplicate_handle_bindings = memory.claims.duplicate_handle_bindings(),
            last_duplicate_handle_binding_at = ?memory.claims.last_duplicate_handle_binding_at(),
            "claims replay complete"
        );
        let (jobs, mut queue) = mpsc::unbounded_channel::<Work>();
        tokio::spawn(async move {
            while let Some(job) = queue.recv().await {
                // A job that panics fails its own caller and no later one.
                if AssertUnwindSafe(job).catch_unwind().await.is_err() {
                    tracing::error!("a write panicked; the writer keeps serving");
                }
            }
        });
        Ok(Writer(Arc::new(Inner {
            log,
            memory: RwLock::new(Arc::new(memory)),
            jobs: Mutex::new(Some(jobs)),
            subscribers: Mutex::default(),
            marks,
            boundaries: Mutex::default(),
            lessons: Mutex::default(),
            covered: Mutex::new(covered),
            #[cfg(any(test, feature = "testing"))]
            queued: Default::default(),
            ended: watch::Sender::new(None),
        })))
    }

    /// **The writer of the log in a database**, which it holds the lock of.
    pub async fn over(pool: &MySqlPool) -> Result<Writer, LogError> {
        let log = crate::dolt_log::DoltLog::open(pool.clone()).await?;
        Self::open(Arc::new(log), Some(pool.clone())).await
    }

    /// The reads of the memory.
    pub fn reads(&self) -> Reads {
        Reads::new(Arc::new(self.clone()))
    }

    /// The writes into the memory and its log, on `clock`'s day.
    pub fn writes(&self, clock: Clock) -> Writes {
        Writes::over_log(Arc::new(self.clone()), clock)
    }

    /// Tell `subscriber` of every committed write, for as long as its owner keeps it.
    pub fn subscribe(&self, subscriber: Weak<dyn Subscriber>) {
        let mut subscribers = self.0.subscribers.lock().expect("the subscribers");
        subscribers.push(subscriber);
    }

    /// Queue `work`, and close the queue behind it when it is the `last`. A caller that stops
    /// waiting does not stop the work, but a call that was given up before it began does not begin.
    fn queue(&self, work: Work, last: bool) -> Work {
        let (admitted, span) = (Instant::now(), tracing::Span::current());
        let (context, writer) = (Context::capture(), self.clone());
        let (done, waiting) = oneshot::channel();
        let job = async move {
            QUEUE_WAIT_SECONDS.observe(admitted.elapsed().as_secs_f64());
            if context.begins() {
                context.run(work).await;
            }
            let _ = done.send(());
            writer.save_lessons().await;
            writer.mark_sessions().await;
        };
        let mut jobs = self.0.jobs.lock().expect("the queue");
        if let Some(jobs) = jobs.as_ref() {
            #[cfg(any(test, feature = "testing"))]
            self.0
                .queued
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = jobs.send(Box::pin(job.instrument(span)));
        }
        if last {
            jobs.take();
        }
        Box::pin(async move { waiting.await.expect("the writer runs the job") })
    }

    /// Run `work` after every accepted write, and accept no other.
    pub fn finish(&self, work: Work) -> Work {
        self.queue(work, true)
    }

    /// **Why the server has to end**, when it has to.
    pub async fn ended(&self) -> String {
        let mut ended = self.0.ended.subscribe();
        let why = ended.wait_for(Option::is_some).await;
        why.expect("the writer holds the sender")
            .clone()
            .expect("the reason that was waited for")
    }

    /// Serve `members` with the memory that holds them.
    fn publish(&self, memory: Memory, members: &[Member]) {
        let marks = members
            .iter()
            .filter_map(|member| session_boundary(&memory, member));
        let mut boundaries = self.0.boundaries.lock().expect("the boundaries");
        boundaries.extend(marks);
        drop(boundaries);
        *self.0.memory.write().expect("the memory") = Arc::new(memory);
        let subscribers = self.0.subscribers.lock().expect("the subscribers").clone();
        for subscriber in subscribers.iter().filter_map(Weak::upgrade) {
            // The write is saved: a panic here must not tell its caller that it failed.
            let told = AssertUnwindSafe(|| subscriber.applied(members));
            if std::panic::catch_unwind(told).is_err() {
                tracing::error!("a subscriber panicked after the write committed");
            }
        }
    }

    /// **Mark in the store's own history where the sessions of the last job start or end** (rule
    /// 197): after its caller has the answer and before the next write. A mark that fails only
    /// logs.
    async fn mark_sessions(&self) {
        let boundaries = std::mem::take(&mut *self.0.boundaries.lock().expect("the boundaries"));
        if let (Some(pool), false) = (&self.0.marks, boundaries.is_empty()) {
            let boundary = boundaries.join("; ");
            let named = boundary.clone();
            let marked = crate::dolt_log::beside_the_log(pool, |connection| {
                Box::pin(async move { crate::dolt::mark(connection, &named).await })
            });
            if let Err(error) = marked.await {
                tracing::warn!(boundary, %error, "store: the boundary was not marked");
            }
        }
    }

    /// **Append the lessons that the last answer told**, after that answer and before the next
    /// write: a read does not wait for them. The memory keeps what the log did not take, because
    /// the run was told it: the run is told again only after a start that no snapshot helps.
    async fn save_lessons(&self) {
        let lessons = self.0.lessons.lock().expect("the lessons").take();
        if let Some(batch) = lessons
            && let Err(error) = self.append(&batch).await
        {
            tracing::warn!(%error, "the lessons of an answer were not saved");
            let mut memory = Memory::clone(&self.now());
            memory.position = batch.header().expected_previous_position;
            *self.0.memory.write().expect("the memory") = Arc::new(memory);
        }
    }

    /// Append `batch`. A write whose end nobody knows ends the server, and so does a conflict.
    async fn append(&self, batch: &SealedBatch) -> Result<(), LogError> {
        let head = batch.header().expected_previous_position;
        let ends = match self.0.log.append(head, batch).await {
            Ok(Append::Committed(_)) => return Ok(()),
            Ok(Append::DefinitelyNotCommitted) => {
                let why = "the write was not committed; send it again";
                return Err(LogError::Store(why.into()));
            }
            Ok(Append::Indeterminate) => LogError::Indeterminate,
            Err(ends @ (LogError::Indeterminate | LogError::Conflict)) => ends,
            Err(error) => return Err(error),
        };
        let why = format!("the memory may differ from the log: {ends}");
        tracing::error!(%why, "THE SERVER ENDS: the next start reads what the log holds");
        self.0.ended.send_replace(Some(why));
        Err(ends)
    }

    /// The last event the newest snapshot holds.
    pub fn covered(&self) -> Position {
        *self.0.covered.lock().expect("the coverage")
    }

    /// Keep the snapshot while the server runs: look `every` so often, until `stop`.
    pub async fn keep_snapshots(&self, every: Duration, behind: u64, stop: CancellationToken) {
        while !stop.is_cancelled() {
            self.keep_snapshot(behind, "").await;
            stop.run_until_cancelled(tokio::time::sleep(every)).await;
        }
    }

    /// **Take a snapshot when the newest one is `behind` events old**, and say so with the
    /// `moment` it was taken at. One that fails costs the next start some time and nothing else.
    pub async fn keep_snapshot(&self, behind: u64, moment: &str) {
        let memory = self.now();
        let covers = memory.position;
        if covers.0.saturating_sub(self.covered().0) < behind {
            return;
        }
        match log_snapshot::take(&*self.0.log, memory, Timestamp::now()).await {
            Ok(()) => {
                let mut covered = self.0.covered.lock().expect("the coverage");
                *covered = covers.max(*covered);
                tracing::info!(covered = covers.0, "snapshot taken{moment}");
            }
            Err(error) => tracing::warn!(
                %error,
                "snapshot not taken{moment}; until one is, a boot replays more of the log"
            ),
        }
    }
}

#[async_trait::async_trait]
impl Keeper for Writer {
    fn now(&self) -> Arc<Memory> {
        self.0.memory.read().expect("the memory").clone()
    }

    fn queued(&self, work: Work) -> Work {
        self.queue(work, false)
    }

    /// **What the memory cannot take never reaches the log**: the batch is read back as a start
    /// reads it, into a copy, before it is sent. Lessons alone are sent once the answer has left.
    async fn submit(&self, members: Vec<Member>, at: Timestamp) -> Result<(), LogError> {
        self.save_lessons().await;
        if self.0.ended.borrow().is_some() {
            return Err(LogError::Store("the server is ending".into()));
        }
        let before = self.now();
        // A start mends a binding that breaks the rules of a handle; a write is refused.
        let claims = members.iter().filter_map(|member| match member {
            Member::Claims(event) => Some(event),
            _ => None,
        });
        let sound = before.claims.check(claims);
        sound.map_err(|why| LogError::Refused(why.to_string()))?;
        let batch = sealed(before.position, &members, at)?;
        let mut after = Memory::clone(&before);
        let members = read_into(&mut after, &batch).map_err(LogError::Refused)?;
        if members.iter().any(|m| matches!(m, Member::Claims(_))) {
            after.refresh_working_on_writers();
        }
        let told = |member: &Member| matches!(member, Member::Teaching(Taught::Recorded { .. }));
        if members.iter().all(told) {
            *self.0.lessons.lock().expect("the lessons") = Some(batch);
        } else {
            self.append(&batch).await?;
        }
        self.publish(after, &members);
        Ok(())
    }
}

/// The members as the batch after `head`.
fn sealed(head: Position, members: &[Member], at: Timestamp) -> Result<SealedBatch, LogError> {
    let members: Vec<Vec<u8>> = members.iter().map(crate::codec::encode).collect();
    let text: Vec<_> = members.iter().map(|m| String::from_utf8_lossy(m)).collect();
    let digest = jojobot_domain::request::digest_of(&format!("{}:{}", head.0, text.join("\n")));
    let id = BatchId(format!("ledger:{digest}"));
    SealedBatch::seal(id, head, at, REPRESENTATION, members)
}

/// **Read one batch of the log into the memory**, and answer its members. One that this build
/// cannot read or the memory cannot take is an error that names its position.
pub(crate) fn read_into(memory: &mut Memory, batch: &SealedBatch) -> Result<Vec<Member>, String> {
    let (held, starts) = (
        memory.position.0,
        batch.header().expected_previous_position.0,
    );
    if starts != held {
        let first = held + 1;
        return Err(format!(
            "the log is missing a batch: no batch holds positions {first} to {starts}"
        ));
    }
    let stored = (batch.range().first.0..).zip(batch.members());
    let read = stored.map(|(position, stored)| {
        let named = |why: String| format!("the log cannot be read at position {position}: {why}");
        let member = crate::codec::decode(stored).map_err(|why| named(why.to_string()))?;
        let applied = memory.apply(&member, Position(position));
        let applied = applied.map_err(|why| named(why.to_string()))?;
        if let Some(former) = applied.replaced_handle
            && let Member::Claims(event) = &member
            && let ClaimEvent::AddressBound { object, address } = &event.payload
        {
            tracing::warn!(
                object = %object.0,
                former,
                current = %address,
                duplicate_handle_bindings = memory.claims.duplicate_handle_bindings(),
                replacing_event_at = ?memory.claims.last_duplicate_handle_binding_at(),
                "a durable claims binding replaced a live handle"
            );
        }
        Ok(member)
    });
    read.collect()
}

/// The words that mark `member` in the store's history, when it starts or ends a session.
fn session_boundary(memory: &Memory, member: &Member) -> Option<String> {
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
    let written = memory.sessions.written(&run.0).ok()?;
    let bot = memory.claims.called(&written.bot);
    Some(format!("session {} ({bot}) {how}", run.0))
}

#[cfg(any(test, feature = "testing"))]
mod testing;
#[cfg(test)]
mod tests;
