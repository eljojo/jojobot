//! **A port that fails the commits a story names**, over the log world. It stands between the
//! served writes and the log's port: a commit it fails stores nothing, so the id it spends stays
//! unspent. Every other commit, every settle and every read go through.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use jojobot_domain::log::LogError;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::log::sessions::SessionEvent;
use jojobot_domain::request::events::LedgerEvent;

/// What a story has armed. Nothing is armed until the story says so.
#[derive(Default)]
pub struct CommitFaults {
    next: AtomicBool,
    refused: Mutex<Option<String>>,
    refusing_counts: AtomicBool,
    stopped: Mutex<Option<Stopped>>,
    held_write: Arc<HeldWrite>,
}

/// **One write a story holds where it enters the writer's queue**: after its verb has made
/// every read it makes outside the writer, and before the writer decides it. A call sent
/// while it is held is decided and saved first.
#[derive(Default)]
pub struct HeldWrite {
    armed: AtomicBool,
    reached: tokio::sync::Notify,
    released: tokio::sync::Notify,
}

impl HeldWrite {
    /// The next write that reaches the writer's queue waits there.
    pub fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    /// What every write passes on its way into the queue. Only the one armed for waits.
    pub async fn pass(&self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            self.reached.notify_one();
            self.released.notified().await;
        }
    }

    /// Returns when a write is held.
    pub async fn reached(&self) {
        self.reached.notified().await;
    }

    /// Lets the held write go on.
    pub fn release(&self) {
        self.released.notify_one();
    }
}

/// How every commit fails once a story stops the log: with or without a request id.
#[derive(Clone, Copy)]
pub enum Stopped {
    Store,
    Refused,
    Conflict,
    Indeterminate,
    /// Only a commit that writes a claim fails, as a store that stopped taking writes.
    Claims,
}

fn store() -> LogError {
    LogError::Store("the store stopped taking writes".into())
}

impl CommitFaults {
    /// The hold the served writes pass through.
    pub fn held_write(&self) -> Arc<HeldWrite> {
        self.held_write.clone()
<<<<<<< aaac18b7bf
||||||| edb7deb7bf
    pub fn assert_failed_mail_commits(&self, kinds: &[&str]) {
        let failed = self
            .failed_mail
            .lock()
            .expect("the faults are not poisoned");
        assert_eq!(failed.len(), kinds.len(), "failed mail appends: {failed:?}");
        for (events, kind) in failed.iter().zip(kinds) {
            assert!(
                events.contains(kind),
                "{kind} was not in the failed append: {events:?}"
            );
        }
=======
    }

    pub fn assert_failed_mail_commits(&self, kinds: &[&str]) {
        let failed = self
            .failed_mail
            .lock()
            .expect("the faults are not poisoned");
        assert_eq!(failed.len(), kinds.len(), "failed mail appends: {failed:?}");
        for (events, kind) in failed.iter().zip(kinds) {
            assert!(
                events.contains(kind),
                "{kind} was not in the failed append: {events:?}"
            );
        }
>>>>>>> 7fc296b069
    }

    /// Every batch of session counts fails from now on, or is taken again.
    pub fn refuse_session_counts(&self, refuse: bool) {
        self.refusing_counts.store(refuse, Ordering::SeqCst);
    }

    /// The next commit of a call under a request id fails once.
    pub fn fail_the_next_whole_commit(&self) {
        self.next.store(true, Ordering::SeqCst);
    }

    /// Every commit of a call under a request id is refused by a rule, with `words`.
    pub fn refuse_whole_commits(&self, words: &str) {
        *self.refused.lock().expect("the faults are not poisoned") = Some(words.to_string());
    }

    /// Every commit from now on fails as `how`.
    pub fn stop(&self, how: Stopped) {
        *self.stopped.lock().expect("the faults are not poisoned") = Some(how);
    }

    fn stopped_for(&self, members: &[Member]) -> Option<LogError> {
        let how = (*self.stopped.lock().expect("the faults are not poisoned"))?;
        match how {
            Stopped::Store => Some(store()),
            Stopped::Refused => Some(LogError::Refused("a rule of the store".into())),
            Stopped::Conflict => Some(LogError::Conflict),
            Stopped::Indeterminate => Some(LogError::Indeterminate),
            Stopped::Claims => members
                .iter()
                .any(|member| matches!(member, Member::Claims(_)))
                .then(store),
        }
    }

    /// The error these members meet, if a fault is armed for them.
    fn meets(&self, members: &[Member]) -> Option<LogError> {
        let counts = members.iter().any(|member| {
            matches!(member, Member::Sessions(event) if matches!(
                event.payload, SessionEvent::UsageCounted { .. } | SessionEvent::ServedCounted { .. }
            ))
        });
        if counts && self.refusing_counts.load(Ordering::SeqCst) {
            return Some(LogError::Store("the store stopped taking counts".into()));
        }
        if let Some(error) = self.stopped_for(members) {
            return Some(error);
        }
        let spends =
            |member: &Member| matches!(member, Member::Ledger(LedgerEvent::RequestCommitted(_)));
        if !members.iter().any(spends) {
            return None;
        }
        if self.next.swap(false, Ordering::SeqCst) {
            return Some(store());
        }
        self.refused
            .lock()
            .expect("the faults are not poisoned")
            .clone()
            .map(LogError::Refused)
    }

    /// The port that holds these faults over `inner`.
    pub fn over(self: &Arc<Self>, inner: Arc<dyn FamilyPort>) -> Arc<dyn FamilyPort> {
        Arc::new(FaultingPort {
            inner,
            faults: self.clone(),
        })
    }
}

struct FaultingPort {
    inner: Arc<dyn FamilyPort>,
    faults: Arc<CommitFaults>,
}

impl FamilyLender for FaultingPort {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        self.inner.lend(read)
    }
}

#[async_trait::async_trait]
impl FamilyPort for FaultingPort {
    async fn settle(&self) -> Result<(), LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(&self, members: Vec<Member>, at: jiff::Timestamp) -> Result<(), LogError> {
        match self.faults.meets(&members) {
            Some(error) => Err(error),
            None => self.inner.submit(members, at).await,
        }
    }
}
