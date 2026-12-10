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

use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, WritePort};
use jojobot_domain::memory::MemoryError;
use jojobot_domain::request::Reservation;
use jojobot_domain::request::events::LedgerEvent;

/// What a story has armed. Nothing is armed until the story says so.
#[derive(Default)]
pub struct CommitFaults {
    next_part: Mutex<BTreeSet<String>>,
    refused_parts: Mutex<BTreeMap<String, String>>,
    next_whole: AtomicBool,
    refused_wholes: Mutex<Option<String>>,
    failed_mail: Mutex<Vec<Vec<&'static str>>>,
    refusing_counts: AtomicBool,
}

impl CommitFaults {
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

    /// The port that holds these faults over `inner`.
    pub fn over(self: &Arc<Self>, inner: Arc<dyn WritePort>) -> Arc<dyn WritePort> {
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
    fn meets(&self, reservation: &Reservation) -> Option<MemoryError> {
        match reservation.part() {
            Some(part) => {
                if self
                    .next_part
                    .lock()
                    .expect("the faults are not poisoned")
                    .remove(part)
                {
                    return Some(MemoryError::Store("the store stopped taking writes".into()));
                }
                self.refused_parts
                    .lock()
                    .expect("the faults are not poisoned")
                    .get(part)
                    .map(|words| MemoryError::Refused(words.clone()))
            }
            None => {
                if self.next_whole.swap(false, Ordering::SeqCst) {
                    return Some(MemoryError::Store("the store stopped taking writes".into()));
                }
                self.refused_wholes
                    .lock()
                    .expect("the faults are not poisoned")
                    .clone()
                    .map(MemoryError::Refused)
            }
        }
    }
}

struct FaultingPort {
    inner: Arc<dyn WritePort>,
    faults: Arc<CommitFaults>,
}

impl ClaimsLender for FaultingPort {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(self.inner.as_ref(), read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for FaultingPort {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl WritePort for FaultingPort {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.inner.settle().await
    }

    fn read_ledger(&self, read: &mut dyn FnMut(&jojobot_domain::request::events::State)) -> bool {
        self.inner.read_ledger(read)
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(Reservation, String)>,
        ledger: Vec<LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        let met = receipt
            .as_ref()
            .and_then(|(reservation, _)| self.faults.meets(reservation));
        if let Some(error) = met {
            // A failed commit tells its reservation, so the id stays unspent.
            if let Some((reservation, _)) = receipt {
                reservation.failed();
            }
            return Err(error);
        }
        self.inner.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<
        Option<(String, jojobot_domain::app::AppReceipt)>,
        jojobot_domain::memory::MemoryError,
    > {
        self.inner.app_attempt(key)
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
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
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
    ) -> Result<(), jojobot_domain::log::LogError> {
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
            return Err(jojobot_domain::log::LogError::Store(
                "the store stopped taking counts".into(),
            ));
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
            return Err(match error {
                MemoryError::Refused(reason) => jojobot_domain::log::LogError::Refused(reason),
                other => jojobot_domain::log::LogError::Store(other.to_string()),
            });
        }
        self.inner.submit(receipt, members, at).await
    }
}
