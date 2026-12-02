//! **Doubles that misbehave on purpose, over the sessions log.** One wrapper of the writer's
//! port, as mail's: it counts the reads the State is lent for, can refuse to lend, and can
//! refuse or fail a batch that holds one kind of event. No second store stands behind it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use jojobot_domain::log::LogError;
use jojobot_domain::log::projection::{FamilyLender, FamilyPort, FamilyView, Member};
use jojobot_domain::log::sessions::{Change, SessionEvent, Window};

use super::*;

type Kind = Box<dyn Fn(&SessionEvent) -> bool + Send + Sync>;

/// **The kinds of event a case refuses or fails**, named, so a case says what it refuses.
/// A close of a run, to any end.
pub(crate) fn closes(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionChanged {
            change: Change::State { .. },
            ..
        }
    )
}

/// A run taken back to active.
pub(crate) fn reopens(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionChanged {
            change: Change::State {
                state: jojobot_domain::session::SessionState::Active,
                ..
            },
            ..
        }
    )
}

/// A wrap window cleared.
pub(crate) fn ends_a_window(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionChanged {
            change: Change::WrapWindow(Window::Closed),
            ..
        }
    )
}

/// A wrap window opened.
pub(crate) fn opens_a_window(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionChanged {
            change: Change::WrapWindow(Window::Open(_)),
            ..
        }
    )
}

/// A key issued to a run, or retired from it.
pub(crate) fn changes_a_key(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionKeyIssued { .. } | SessionEvent::SessionKeyRetired { .. }
    )
}

/// A focus moved.
pub(crate) fn moves_focus(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::SessionChanged {
            change: Change::Focus(_),
            ..
        }
    )
}

/// An entry written to a run's chronology.
pub(crate) fn writes_an_entry(event: &SessionEvent) -> bool {
    matches!(event, SessionEvent::JournalEntryWritten { .. })
}

pub(crate) struct SessionFaults {
    inner: Arc<dyn FamilyPort>,
    reads: AtomicUsize,
    fail_at: AtomicUsize,
    down: AtomicBool,
    /// A batch holding an event of this kind is refused whole; nothing lands.
    refusing: Mutex<Option<Kind>>,
    /// A batch holding an event of this kind lands, and the call is told it failed.
    landing_then_failing: Mutex<Option<Kind>>,
    /// Whether a write gives the runtime a chance to run another task before and after it
    /// lands, as a round trip to a real store does and the in-memory writer never does.
    yielding: AtomicBool,
    /// A hold the first write waits at until the case lets it go.
    parked: Mutex<Option<Arc<super::scripted::Hold>>>,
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
            yielding: AtomicBool::new(false),
            parked: Mutex::new(None),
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

    /// Whether every write yields to the runtime before and after it lands, so two calls on
    /// one runtime interleave inside their read-then-write spans.
    pub(crate) fn yielding(&self, on: bool) {
        self.yielding.store(on, SeqCst);
    }

    /// Make the first write wait at `hold` until the case releases it, so the case decides
    /// where a read and a write meet.
    pub(crate) fn park_writes(&self, hold: Arc<super::scripted::Hold>) {
        *self.parked.lock().expect("the hold") = Some(hold);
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
        let hold = self.parked.lock().expect("the hold").clone();
        if let Some(hold) = hold {
            hold.pass().await;
        }
        if self.yielding.load(SeqCst) {
            tokio::task::yield_now().await;
        }
        self.inner.submit(receipt, members, at).await?;
        if self.yielding.load(SeqCst) {
            tokio::task::yield_now().await;
        }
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
    use crate::harness::make_bot;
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

    fn changed(change: Change) -> SessionEvent {
        SessionEvent::SessionChanged {
            run: jojobot_domain::log::RunId("abc123".into()),
            change,
            at: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    /// **Each kind picks out its own event and no other**, so a case that refuses one kind
    /// does not refuse a neighbour: a close is no reopen, a window cleared is no close, a
    /// focus is no state.
    #[test]
    fn each_kind_of_event_picks_out_its_own_and_no_neighbour() {
        use jojobot_domain::session::SessionState;
        let close = changed(Change::State {
            state: SessionState::Wrapped,
            by: None,
            displaced_by: None,
        });
        let reopen = changed(Change::State {
            state: SessionState::Active,
            by: None,
            displaced_by: None,
        });
        let window = changed(Change::WrapWindow(Window::Closed));
        let focus = changed(Change::Focus("reading".into()));
        assert!(
            closes(&close) && closes(&reopen),
            "a state change is a close or a reopen"
        );
        assert!(reopens(&reopen) && !reopens(&close));
        assert!(ends_a_window(&window) && !ends_a_window(&close) && !closes(&window));
        assert!(moves_focus(&focus) && !moves_focus(&close) && !closes(&focus));
        assert!(!changes_a_key(&close) && !writes_an_entry(&focus));
    }

    /// **A parked write waits for the case and then lands.** The run is not on the log while
    /// the write waits at the hold, and is once it is let go.
    #[tokio::test]
    async fn a_parked_write_waits_for_the_case_and_then_lands() {
        let (jojobot, served) = with_sessions_port_and_memory(Arc::new(InMemorySessions::new()));
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        make_bot(&jojobot, "gamma").await;
        let hold = super::super::scripted::Hold::new();
        faults.park_writes(hold.clone());
        let writing = tokio::spawn({
            let jojobot = jojobot.clone();
            async move {
                seed_run(
                    &jojobot,
                    "gamma",
                    "abc123",
                    "working",
                    jiff::Timestamp::now(),
                )
                .await
            }
        });
        hold.parked().await;
        assert!(
            crate::session::probes::runs_of(&jojobot, "bot:gamma").is_empty(),
            "the write is parked, so the run is not on the log"
        );
        hold.release();
        writing.await.expect("the write lands once let go");
        assert_eq!(
            crate::session::probes::runs_of(&jojobot, "bot:gamma").len(),
            1
        );
    }

    /// **A write that yields lets another task run between its decision and its landing, and
    /// the writer's queue still lands both.** Two runs begun at once with the wrapper
    /// yielding both reach the log; a wrapper that dropped one under interleaving fails here.
    #[tokio::test]
    async fn yielding_writes_interleave_and_both_land() {
        let (jojobot, served) = with_sessions_port_and_memory(Arc::new(InMemorySessions::new()));
        let (jojobot, faults) = SessionFaults::over(&served, jojobot);
        make_bot(&jojobot, "gamma").await;
        faults.yielding(true);
        let now = jiff::Timestamp::now();
        let (a, b) = tokio::join!(
            seed_run(&jojobot, "gamma", "abc123", "first", now),
            seed_run(&jojobot, "gamma", "abc124", "second", now),
        );
        assert_ne!(a, b);
        assert_eq!(
            crate::session::probes::runs_of(&jojobot, "bot:gamma").len(),
            2
        );
    }
}
