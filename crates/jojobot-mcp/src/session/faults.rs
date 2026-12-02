//! **Doubles that misbehave on purpose, over the sessions log.** One wrapper of the writer's
//! port, as mail's: it counts the reads the State is lent for, can refuse to lend, and can
//! refuse or fail a batch that holds one kind of event. No second store stands behind it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use jojobot_domain::log::LogError;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::log::sessions::SessionEvent;

use super::*;

type Kind = Box<dyn Fn(&SessionEvent) -> bool + Send + Sync>;

pub(crate) struct SessionFaults {
    inner: Arc<dyn FamilyPort>,
    reads: AtomicUsize,
    fail_at: AtomicUsize,
    down: AtomicBool,
    /// A batch holding an event of this kind is refused whole; nothing lands.
    refusing: Mutex<Option<Kind>>,
    /// A batch holding an event of this kind lands, and the call is told it failed.
    landing_then_failing: Mutex<Option<Kind>>,
}

impl SessionFaults {
    /// **The handler, with its sessions door over this wrapper.** The world and the writer's
    /// queue are the handler's own, so what the wrapper lets through lands where every other
    /// verb reads it.
    pub(crate) fn over(served: &crate::harness::Served, jojobot: Jojobot) -> (Jojobot, Arc<Self>) {
        let faults = Arc::new(Self {
            inner: served.writer().family_port(),
            reads: AtomicUsize::new(0),
            fail_at: AtomicUsize::new(0),
            down: AtomicBool::new(false),
            refusing: Mutex::new(None),
            landing_then_failing: Mutex::new(None),
        });
        let mut jojobot = jojobot;
        jojobot.session_log = jojobot_domain::log::command::Log::new(faults.clone(), "sessions")
            .serialised_by(served.writer().serial());
        (jojobot, faults)
    }

    /// How many times the State has been lent so far.
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(SeqCst)
    }

    /// Refuse to lend the State on the `n`th read from now, once.
    pub(crate) fn fail_after_reads(&self, n: usize) {
        self.fail_at.store(self.reads() + n, SeqCst);
    }

    /// Whether every read is refused.
    pub(crate) fn read_down(&self, on: bool) {
        self.down.store(on, SeqCst);
    }

    /// Refuse every batch that holds an event this picks out.
    pub(crate) fn refuse(&self, kind: impl Fn(&SessionEvent) -> bool + Send + Sync + 'static) {
        *self.refusing.lock().expect("the refusal") = Some(Box::new(kind));
    }

    /// Let every batch that holds an event this picks out land, and tell its caller it failed.
    pub(crate) fn land_then_fail(
        &self,
        kind: impl Fn(&SessionEvent) -> bool + Send + Sync + 'static,
    ) {
        *self.landing_then_failing.lock().expect("the failure") = Some(Box::new(kind));
    }

    /// Stop refusing and failing.
    pub(crate) fn lift(&self) {
        *self.refusing.lock().expect("the refusal") = None;
        *self.landing_then_failing.lock().expect("the failure") = None;
    }
}

fn holds(kind: &Mutex<Option<Kind>>, members: &[Member]) -> bool {
    let kind = kind.lock().expect("the fault");
    let Some(kind) = kind.as_ref() else {
        return false;
    };
    members.iter().any(|member| match member {
        Member::Sessions(event) => kind(&event.payload),
        _ => false,
    })
}

impl FamilyLender for SessionFaults {
    fn lend(&self, read: &mut dyn FnMut(FamilyView<'_>)) -> bool {
        let n = self.reads.fetch_add(1, SeqCst) + 1;
        if self.down.load(SeqCst) || self.fail_at.compare_exchange(n, 0, SeqCst, SeqCst).is_ok() {
            return false;
        }
        self.inner.lend(read)
    }
}

#[async_trait::async_trait]
impl FamilyPort for SessionFaults {
    async fn settle(&self) -> Result<(), LogError> {
        self.inner.settle().await
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<Member>,
        at: jiff::Timestamp,
    ) -> Result<(), LogError> {
        if holds(&self.refusing, &members) {
            if let Some((held, _)) = receipt {
                held.failed();
            }
            return Err(LogError::Store(
                "the sessions log refuses this write".into(),
            ));
        }
        let fail_after_landing = holds(&self.landing_then_failing, &members);
        self.inner.submit(receipt, members, at).await?;
        if fail_after_landing {
            return Err(LogError::Store(
                "the write landed and its answer was lost".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::testing::*;

    /// **The wrapper counts the reads the State is lent for, refuses the one it is told to,
    /// and refuses all of them while it is down.** Each is asserted beside the read that goes
    /// through, so a wrapper that refuses everything or nothing fails here.
    #[tokio::test]
    async fn the_wrapper_counts_reads_and_refuses_the_one_it_is_told_to() {
        let (jojobot, served) = with_sessions_port_and_memory(Arc::new(InMemorySessions::new()));
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        let lend = || jojobot.session_log.read(|_| ());

        let before = faults.reads();
        assert!(lend().is_some());
        assert_eq!(faults.reads(), before + 1, "a read is counted");

        faults.fail_after_reads(2);
        assert!(
            lend().is_some(),
            "the read before the named one goes through"
        );
        assert!(lend().is_none(), "the named read is refused");
        assert!(lend().is_some(), "and only that one");

        faults.read_down(true);
        assert!(
            lend().is_none() && lend().is_none(),
            "every read while it is down"
        );
        faults.read_down(false);
        assert!(lend().is_some(), "and they answer again when it is not");
    }
}
