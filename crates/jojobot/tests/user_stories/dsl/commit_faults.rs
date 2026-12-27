//! **A port that fails the commits a story names**, over the log world. It stands between the
//! served writes and the log's port: a commit it fails stores nothing and tells its
//! reservation, as the seam's port does, so the id stays unspent and a resend finds the part
//! open. Every other commit, every settle and every read go through.
//!
//! The faults are the ones the fake's request ledger had: the next commit of a named part
//! fails once, the next commit of a whole call fails once, every whole commit is refused by a
//! rule, and every commit of a named part is refused by a rule.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use jojobot_domain::log::LogError;
use jojobot_domain::log::projection::FamilyPort;
use jojobot_domain::request::Reservation;

/// What a story has armed. Nothing is armed until the story says so.
#[derive(Default)]
pub struct CommitFaults {
    next_part: Mutex<BTreeSet<String>>,
    refused_parts: Mutex<BTreeMap<String, String>>,
    next_whole: AtomicBool,
    refused_wholes: Mutex<Option<String>>,
    failed_mail: Mutex<Vec<Vec<&'static str>>>,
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

impl CommitFaults {
    /// The hold the served writes pass through.
    pub fn held_write(&self) -> Arc<HeldWrite> {
        self.held_write.clone()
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
    }

    /// Every batch of session counts fails from now on, or is taken again.
    pub fn refuse_session_counts(&self, refuse: bool) {
        self.refusing_counts.store(refuse, Ordering::SeqCst);
    }

    /// The next commit of `part` fails once and stores nothing.
    pub fn fail_the_next_commit_of(&self, part: &str) {
        self.next_part
            .lock()
            .expect("the faults are not poisoned")
            .insert(part.to_string());
    }

    /// The next commit of a whole call fails once and stores nothing.
    pub fn fail_the_next_whole_commit(&self) {
        self.next_whole.store(true, Ordering::SeqCst);
    }

    /// Every commit of a whole call is refused by a rule, with `words`.
    pub fn refuse_whole_commits(&self, words: &str) {
        *self
            .refused_wholes
            .lock()
            .expect("the faults are not poisoned") = Some(words.to_string());
    }

    /// Every commit of `part` is refused by a rule, with `words`.
    pub fn refuse_every_commit_of(&self, part: &str, words: &str) {
        self.refused_parts
            .lock()
            .expect("the faults are not poisoned")
            .insert(part.to_string(), words.to_string());
    }

    /// Every commit from now on fails as `how`.
    pub fn stop(&self, how: Stopped) {
        *self.stopped.lock().expect("the faults are not poisoned") = Some(how);
    }

    fn stopped_for(&self, members: &[jojobot_domain::log::projection::Member]) -> Option<LogError> {
        let how = (*self.stopped.lock().expect("the faults are not poisoned"))?;
        let store = || LogError::Store("the store stopped taking writes".into());
        match how {
            Stopped::Store => Some(store()),
            Stopped::Refused => Some(LogError::Refused("a rule of the store".into())),
            Stopped::Conflict => Some(LogError::Conflict),
            Stopped::Indeterminate => Some(LogError::Indeterminate),
            Stopped::Claims => members
                .iter()
                .any(|member| matches!(member, jojobot_domain::log::projection::Member::Claims(_)))
                .then(store),
        }
    }

    /// The port that holds these faults over `inner`.
    pub fn over(self: &Arc<Self>, inner: Arc<dyn FamilyPort>) -> Arc<dyn FamilyPort> {
        Arc::new(FaultingPort {
            inner,
            faults: self.clone(),
        })
    }

    pub fn over_families(
        self: &Arc<Self>,
        inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        Arc::new(FaultingFamilyPort {
            inner,
            faults: self.clone(),
        })
    }

    /// The error the commit of a reservation meets, if a fault is armed for it.
    fn meets(&self, reservation: &Reservation) -> Option<LogError> {
        match reservation.part() {
            Some(part) => {
                if self
                    .next_part
                    .lock()
                    .expect("the faults are not poisoned")
                    .remove(part)
                {
                    return Some(LogError::Store("the store stopped taking writes".into()));
                }
                self.refused_parts
                    .lock()
                    .expect("the faults are not poisoned")
                    .get(part)
                    .map(|words| LogError::Refused(words.clone()))
            }
            None => {
                if self.next_whole.swap(false, Ordering::SeqCst) {
                    return Some(LogError::Store("the store stopped taking writes".into()));
                }
                self.refused_wholes
                    .lock()
                    .expect("the faults are not poisoned")
                    .clone()
                    .map(LogError::Refused)
            }
        }
    }
}

struct FaultingPort {
    inner: Arc<dyn FamilyPort>,
    faults: Arc<CommitFaults>,
}

impl jojobot_domain::log::projection::FamilyLender for FaultingPort {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for FaultingPort {
    async fn settle(&self) -> Result<(), LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), LogError> {
        let met = self.faults.stopped_for(&members).or_else(|| {
            receipt
                .as_ref()
                .and_then(|(reservation, _)| self.faults.meets(reservation))
        });
        if let Some(error) = met {
            // A failed commit tells its reservation, so the id stays unspent.
            if let Some((reservation, _)) = receipt {
                reservation.failed();
            }
            return Err(error);
        }
        self.inner.submit(receipt, members, at).await
    }
}

struct FaultingFamilyPort {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    faults: Arc<CommitFaults>,
}

impl jojobot_domain::log::projection::FamilyLender for FaultingFamilyPort {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        self.inner.lend(read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for FaultingFamilyPort {
    async fn settle(&self) -> Result<(), LogError> {
        self.inner.settle().await
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), LogError> {
        let counts = members.iter().any(|member| {
            matches!(
                member,
                jojobot_domain::log::projection::Member::Sessions(event)
                    if matches!(
                        event.payload,
                        jojobot_domain::log::sessions::SessionEvent::UsageCounted { .. }
                            | jojobot_domain::log::sessions::SessionEvent::ServedCounted { .. }
                    )
            )
        });
        if counts && self.faults.refusing_counts.load(Ordering::SeqCst) {
            return Err(LogError::Store("the store stopped taking counts".into()));
        }
        if let Some(error) = self.faults.stopped_for(&members) {
            if let Some((held, _)) = receipt {
                held.failed();
            }
            return Err(error);
        }
        if let Some(error) = receipt
            .as_ref()
            .and_then(|(held, _)| self.faults.meets(held))
        {
            self.faults
                .failed_mail
                .lock()
                .expect("the faults are not poisoned")
                .push(
                    members
                        .iter()
                        .filter_map(|member| match member {
                            jojobot_domain::log::projection::Member::Mail(event) => {
                                Some(event.payload.kind())
                            }
                            _ => None,
                        })
                        .collect(),
                );
            if let Some((held, _)) = receipt {
                held.failed();
            }
            return Err(error);
        }
        self.inner.submit(receipt, members, at).await
    }
}
