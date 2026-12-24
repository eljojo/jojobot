//! [`CountedTeachings`] — a teaching ledger that counts every call reaching the store beneath
//! it, and yields where the store yields. Each call is a **read** or a **write**, because a
//! write goes to the store by design and a read must not.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use jojobot_domain::session::Sid;
use jojobot_domain::teaching::{TeachingError, Teachings};

/// How a counted call reaches the store.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Write,
}

/// The calls made, by name, since the last [`reset`](Calls::reset).
#[derive(Default)]
pub struct Calls {
    seen: std::sync::Mutex<BTreeMap<&'static str, (Kind, usize)>>,
    /// While set, the reads that fill an image fail.
    unreachable: std::sync::atomic::AtomicBool,
    /// Set once: the selected call pauses until the fixture releases it.
    hang_after: std::sync::Mutex<Option<&'static str>>,
    /// Told when the selected call has paused.
    hung: tokio::sync::Notify,
    released: tokio::sync::Notify,
    lose_begin_reply: std::sync::atomic::AtomicBool,
}

impl Calls {
    /// Lose a successful begin's receipt after its real commit.
    pub fn lose_next_begin_reply(&self) {
        self.lose_begin_reply
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn hit(&self, name: &'static str, kind: Kind) {
        self.seen
            .lock()
            .expect("count lock")
            .entry(name)
            .or_insert((kind, 0))
            .1 += 1;
    }

    fn total(&self, kind: Kind) -> usize {
        self.seen
            .lock()
            .expect("count lock")
            .values()
            .filter(|(k, _)| *k == kind)
            .map(|(_, n)| n)
            .sum()
    }

    /// Reads made since the last reset.
    pub fn reads(&self) -> usize {
        self.total(Kind::Read)
    }

    /// Writes made since the last reset.
    pub fn writes(&self) -> usize {
        self.total(Kind::Write)
    }

    /// Every call since the last reset, by name — what a failed assertion
    /// prints, so a reader sees WHICH call reached the store.
    pub fn seen(&self) -> BTreeMap<&'static str, usize> {
        self.seen
            .lock()
            .expect("count lock")
            .iter()
            .map(|(name, (_, n))| (*name, *n))
            .collect()
    }

    pub fn reset(&self) {
        self.seen.lock().expect("count lock").clear();
    }

    /// **A store that cannot be reached for the reads that fill an image.** Those
    /// reads fail while `down` is set; every other call, writes included, goes
    /// through, so a case can fail a first fill and let the store recover.
    pub fn set_unreachable(&self, down: bool) {
        self.unreachable
            .store(down, std::sync::atomic::Ordering::SeqCst);
    }

    /// **The next call of `name` commits and its caller never hears.** The store
    /// writes, then the call stays pending, so a caller that stops waiting drops a
    /// future whose write already landed. Every write verb of the three ports
    /// hangs.
    pub fn hang_after_next(&self, name: &'static str) {
        *self.hang_after.lock().expect("count lock") = Some(name);
    }

    /// Writes pause after their commit; `all_sessions` pauses before its read,
    /// letting a fixture observe the rail during recovery.
    pub async fn hung(&self) {
        self.hung.notified().await;
    }

    /// Let the owned write finish after its caller has stopped waiting.
    pub fn release_hung(&self) {
        self.released.notify_one();
    }

    async fn hang_if_armed(&self, name: &'static str) {
        let armed = {
            let mut slot = self.hang_after.lock().expect("count lock");
            match *slot == Some(name) {
                true => slot.take().is_some(),
                false => false,
            }
        };
        if armed {
            self.hung.notify_one();
            self.released.notified().await;
        }
    }

    /// The message a fill read fails with while the store is unreachable.
    fn outage(&self) -> Result<(), String> {
        match self.unreachable.load(std::sync::atomic::Ordering::SeqCst) {
            true => Err("the store is unreachable".to_string()),
            false => Ok(()),
        }
    }
}

/// A teaching ledger that counts the calls made to it.
pub struct CountedTeachings {
    inner: Arc<dyn Teachings>,
    pub calls: Calls,
}

impl CountedTeachings {
    pub fn new(inner: Arc<dyn Teachings>) -> Self {
        CountedTeachings {
            inner,
            calls: Calls::default(),
        }
    }
}

#[async_trait]
impl Teachings for CountedTeachings {
    async fn first_contact(
        &self,
        sid: &Sid,
        domain: &str,
        at: Timestamp,
    ) -> Result<bool, TeachingError> {
        self.calls.hit("first_contact", Kind::Write);
        let landed = self.inner.first_contact(sid, domain, at).await;
        self.calls.hang_if_armed("first_contact").await;
        landed
    }
    async fn first_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        at: Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, TeachingError> {
        self.calls.hit(
            jojobot_domain::log::watch::Operation::FirstContacts.as_str(),
            Kind::Write,
        );
        let landed = self.inner.first_contacts(sid, domains, at).await;
        self.calls.hang_if_armed("first_contacts").await;
        landed
    }

    async fn select_contacts(
        &self,
        sid: &Sid,
        domains: &[String],
        select: jojobot_domain::teaching::ContactSelection,
        at: Timestamp,
    ) -> Result<std::collections::BTreeSet<String>, TeachingError> {
        self.calls.hit(
            jojobot_domain::log::watch::Operation::SelectContacts.as_str(),
            Kind::Write,
        );
        let landed = self.inner.select_contacts(sid, domains, select, at).await;
        self.calls.hang_if_armed("select_contacts").await;
        landed
    }

    async fn has_contact(&self, sid: &Sid, domain: &str) -> Result<bool, TeachingError> {
        self.calls.hit("has_contact", Kind::Read);
        self.calls.outage().map_err(TeachingError::Store)?;
        self.inner.has_contact(sid, domain).await
    }
    async fn forget(&self, sid: &Sid) -> Result<(), TeachingError> {
        self.calls.hit("forget", Kind::Write);
        let landed = self.inner.forget(sid).await;
        self.calls.hang_if_armed("forget").await;
        landed
    }
    async fn taught(&self) -> Result<Option<Vec<(Sid, String)>>, TeachingError> {
        self.calls.hit("taught", Kind::Read);
        self.calls.outage().map_err(TeachingError::Store)?;
        self.inner.taught().await
    }
}
