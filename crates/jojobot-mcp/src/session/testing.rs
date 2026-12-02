//! **Sessions' test fixtures** — the bots a test boots, the runs it leaves in
//! particular states, and the stores that misbehave on purpose.
//!
//! Named for the context they belong to, mirroring `jojobot_domain::session::
//! testing`. What builds a handler — including one already booted as somebody —
//! lives in [`crate::harness`]: an identity is every context's business, not
//! this one's.

use super::*;
use crate::harness::*;
use crate::memory::testing::SpySearch;

use jojobot_domain::session::Sid;
use std::sync::Mutex;

/// A distinct, well-shaped handle for a fixture, from any number a call site
/// has to hand — usually `line!()`.
///
/// **The bound is stated, not arithmetic.** This was `line!() % 1000` written
/// inline, which reads as "keep it in range" and is a no-op whenever the file
/// is under a thousand lines — so clippy calls it dead the moment the code
/// moves to a lower line, which is exactly what the reshuffle did. A handle is
/// [`SID_LEN`](jojobot_domain::session::SID_LEN) characters and that is the
/// actual requirement.
pub(crate) fn fixture_sid(nth: u32) -> Sid {
    Sid(format!("t{:03}", nth % 1_000))
}
pub(crate) use jojobot_domain::session::testing::InMemorySessions;

/// Boot as this bot and pick up the one run it is offered — what a reconnect
/// does, now that a boot finding work in flight hands back a choice rather
/// than a handle.
pub(crate) async fn resumed(jojobot: &Jojobot, name: &str) -> String {
    let offered = boot(jojobot, name).await;
    let choice = offered["session"]["choices"][0]["run"]
        .as_str()
        .unwrap_or_else(|| panic!("{name} was offered nothing to resume: {offered}"))
        .to_string();
    sid_of(&boot_answering(jojobot, name, &choice).await).expect("the resumed handle")
}

/// A handle addressing a card that already exists — what a restart rebuilds
/// off the board, and the only way to name one particular run now that the
/// handle is the address.
pub(crate) fn as_run(jojobot: &Jojobot, bot: &str, card: &SessionId) -> String {
    jojobot
        .registry
        .mint_on_card(&EntityId::new(EntityKind::BOT, bot), card.clone())
        .key
}

/// Close a session the way the sweep would, and put its last beat far
/// enough back that it reads as that old.
pub(crate) async fn abandoned_run(
    store: &InMemorySessions,
    bot: &str,
    focus: &str,
    hours_ago: i64,
) -> Session {
    let begun = store
        .begin(NewSession {
            started_on: None,
            timezone: None,
            bot: EntityId(format!("bot:{bot}")),
            sid: Sid(format!("t{:03}", hours_ago.rem_euclid(1000))),
            focus: focus.into(),
            started_at: jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours_ago),
            id: None,
            key_hash: None,
        })
        .await
        .expect("begin ok");
    store
        .close(&begun.id, SessionState::Abandoned)
        .await
        .expect("close ok");
    store.read_session(&begun.id).await.expect("read ok")
}

/// A handler over **any** `Sessions` implementation — the doubles that misbehave
/// on purpose, which are not `InMemorySessions` and cannot go through
/// [`with_sessions`].
/// **Hands back the memory port too**, so a caller can provision below the
/// surface. A session double that is primed to fail on its Nth `begin` counts
/// the fixture's own writes otherwise — standing a bot up is an attributed
/// write now, so it starts a session and consumes the failure the test meant
/// for its own first journal.
pub(crate) fn with_sessions_port_and_memory(
    sessions: Arc<dyn Sessions>,
) -> (Jojobot, crate::harness::Served) {
    let served = crate::harness::Served::bare();
    let jojobot = Jojobot::new(
        served.ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        sessions,
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone());
    (jojobot, served)
}

/// A handler over a session store the test still holds a typed handle to.
pub(crate) fn with_sessions(sessions: Arc<InMemorySessions>) -> Jojobot {
    connection(crate::harness::Served::bare(), sessions)
}

/// A second connection to the same worlds — what a reconnect or a device hop
/// builds. The binding is per handler, so this is the only way to test that
/// resuming reads the board rather than remembering anything.
pub(crate) fn connection(
    served: crate::harness::Served,
    sessions: Arc<InMemorySessions>,
) -> Jojobot {
    connection_sharing(served, sessions, crate::harness::seeded_registry())
}

/// The same, over a registry the caller keeps — what two connections of one
/// PROCESS share, and the only way a handle outlives the connection it was
/// handed to.
pub(crate) fn connection_sharing(
    served: crate::harness::Served,
    sessions: Arc<InMemorySessions>,
    registry: Arc<sid::SessionRegistry>,
) -> Jojobot {
    Jojobot::new(
        served.ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        sessions,
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        registry,
    )
    .with_reads(served.reads)
    .with_writes(served.writes)
}

/// **A client with no session affinity — a FRESH connection per tool call.**
///
/// This is what production clients actually present. The service factory
/// builds one handler per MCP session, so a client that does not hold one
/// across a conversation gets a new handler — and a new, empty binding —
/// for every single call. Both claude.ai and ChatGPT do exactly this:
/// the boot succeeds, and the journal on the very next call finds nobody
/// home.
///
/// **This stays in the suite permanently.** Every other test here holds a
/// handle across calls, which is the shape no real client has, and that is
/// the gap this whole class of bug shipped through.
pub(crate) struct NoAffinity {
    pub(crate) served: crate::harness::Served,
    pub(crate) sessions: Arc<InMemorySessions>,
    pub(crate) mailboxes: Arc<jojobot_domain::log::mail::Mail>,
    pub(crate) teachings: Arc<jojobot_domain::teaching::testing::InMemoryTeachings>,
    /// Process-wide, exactly as it is in production: the connections come
    /// and go, the handles this process issued do not.
    pub(crate) registry: Arc<sid::SessionRegistry>,
}

pub(crate) async fn journal_entry(jojobot: &Jojobot, sid: &str, entry: &str) -> serde_json::Value {
    let result = jojobot
        .journal(Parameters(JournalArgs {
            request_id: None,
            working_on: None,
            entry: entry.into(),
            focus: None,
            sid: sid.into(),
        }))
        .await
        .expect("journal call ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// A session store whose **first `begin` commits and then fails** — the shape
/// a real store takes when its write lands and its read-back does not.
///
/// `put` is a write followed by a read: a dropped response or a transient fault
/// on the second call returns `Err` with the row already on the page. Nothing
/// distinguishes that from a write that never happened, so the caller retries
/// with the handle it still holds. This double is the only way to see it.
pub(crate) struct CommitsThenFails {
    pub(crate) inner: Arc<InMemorySessions>,
    pub(crate) failed_once: Mutex<bool>,
}

impl CommitsThenFails {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(InMemorySessions::new()),
            failed_once: Mutex::new(false),
        }
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = inner)]
impl Sessions for CommitsThenFails {
    async fn begin(&self, new: NewSession) -> Result<Session, SessionError> {
        // The write lands either way — that is the whole point.
        let begun = self.inner.begin(new).await?;
        let mut failed = self.failed_once.lock().expect("lock");
        if !*failed {
            *failed = true;
            return Err(SessionError::Store(
                "the row committed and the read-back did not".into(),
            ));
        }
        Ok(begun)
    }
}

/// A session store whose `close` refuses until it is told not to — the
/// transient failure a wrap is most likely to meet, and the only one that
/// leaves both writes already done.
pub(crate) struct RefusingClose {
    pub(crate) inner: InMemorySessions,
    pub(crate) refuse: std::sync::atomic::AtomicBool,
}

/// A handler over a store whose close refuses, and the handle a boot as
/// `gamma` hands back — the fixture both wrap-retry specs start from.
pub(crate) async fn refusing_close() -> (Jojobot, Arc<RefusingClose>, crate::harness::Served, String)
{
    let store = Arc::new(RefusingClose::new());
    let served = crate::harness::Served::bare();
    let jojobot = Jojobot::new(
        crate::harness::Served::bare().ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        store.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone());
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    (jojobot, store, served, sid)
}

/// [`refusing_close`] with the sessions port wrapped in the mention wrapper, as
/// the served stack wraps it: a handle written into an entry is resolved on the
/// way in and rendered on the way out, so the chronology reads back differently
/// from what was sent. The store handle is the bare one beneath, to read what is
/// stored and to let the close through.
pub(crate) async fn refusing_close_mentioned()
-> (Jojobot, Arc<RefusingClose>, crate::harness::Served, String) {
    let store = Arc::new(RefusingClose::new());
    let served = crate::harness::Served::bare();
    // The wrapper looks handles up in the reads of the served world, as the boot gives
    // them: the case names a handle that exists nowhere, so the world answers it as
    // the served stack does.
    let mentioned = Arc::new(jojobot_domain::session::mention::Mentioning::new(
        store.clone(),
        Arc::new(served.reads.clone()),
    ));
    let jojobot = Jojobot::new(
        crate::harness::Served::bare().ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        mentioned,
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone());
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    (jojobot, store, served, sid)
}

/// **A session store whose `set_focus` fails while `append` works** — the
/// exact half-success a journal call met in production, and the only failure
/// on this surface that leaves the caller holding a committed write behind an
/// error.
pub(crate) struct RefusingFocus(pub(crate) InMemorySessions);

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = 0)]
impl Sessions for RefusingFocus {
    async fn set_focus(&self, _: &SessionId, _: &str) -> Result<Session, SessionError> {
        Err(SessionError::Store(
            "the focus cell on the page could not be written".into(),
        ))
    }
    async fn set_timezone(&self, _: &SessionId, _: Option<&str>) -> Result<Session, SessionError> {
        Err(SessionError::Store(
            "the timezone cell on the page could not be written".into(),
        ))
    }
}

/// **A session store that cannot clear a wrap window** while everything else
/// works — the failure that leaves a window standing after a newer run began.
pub(crate) struct RefusingWindowClear(pub(crate) InMemorySessions);

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = 0)]
impl Sessions for RefusingWindowClear {
    async fn set_wrap_window(
        &self,
        id: &SessionId,
        window: Option<WrapWindow>,
    ) -> Result<Session, SessionError> {
        if window.is_none() {
            return Err(SessionError::Store(
                "the window cell on the page could not be cleared".into(),
            ));
        }
        self.0.set_wrap_window(id, window).await
    }
}

/// **A session store that refuses one kind of write while everything else
/// works**, each refusal switched on and off by the case: a run's key, or the
/// reopening of a stopped run. Writing the word that voids a key still lands
/// while the key refusal is on, because taking a key away is what a failed
/// issue falls back to.
pub(crate) struct Refusing {
    pub(crate) inner: InMemorySessions,
    pub(crate) key_fails: std::sync::atomic::AtomicBool,
    pub(crate) reopen_fails: std::sync::atomic::AtomicBool,
    /// Whether the write that takes a run's key away is refused too.
    pub(crate) void_fails: std::sync::atomic::AtomicBool,
    /// Whether opening a wrap window is refused.
    pub(crate) open_fails: std::sync::atomic::AtomicBool,
    /// Whether reading a run's change history is refused.
    pub(crate) history_fails: std::sync::atomic::AtomicBool,
}

impl Refusing {
    /// A store that refuses every key write from the start.
    pub(crate) fn refusing_keys() -> Self {
        Refusing {
            inner: InMemorySessions::new(),
            key_fails: true.into(),
            reopen_fails: false.into(),
            void_fails: false.into(),
            open_fails: false.into(),
            history_fails: false.into(),
        }
    }

    /// A store that refuses to reopen a stopped run from the start.
    pub(crate) fn refusing_reopens() -> Self {
        Refusing {
            inner: InMemorySessions::new(),
            key_fails: false.into(),
            reopen_fails: true.into(),
            void_fails: false.into(),
            open_fails: false.into(),
            history_fails: false.into(),
        }
    }

    /// A store that refuses nothing until the case switches a refusal on.
    pub(crate) fn refusing_nothing() -> Self {
        Refusing {
            inner: InMemorySessions::new(),
            key_fails: false.into(),
            reopen_fails: false.into(),
            void_fails: false.into(),
            open_fails: false.into(),
            history_fails: false.into(),
        }
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = inner)]
impl Sessions for Refusing {
    async fn set_wrap_window(
        &self,
        id: &SessionId,
        window: Option<WrapWindow>,
    ) -> Result<Session, SessionError> {
        if matches!(window, Some(WrapWindow::Open(_)))
            && self.open_fails.load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(SessionError::Store(
                "the window cell on the page could not be written".into(),
            ));
        }
        self.inner.set_wrap_window(id, window).await
    }
    async fn reopen(&self, id: &SessionId) -> Result<Session, SessionError> {
        if self.reopen_fails.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SessionError::Store(
                "the state cell on the page could not be written".into(),
            ));
        }
        self.inner.reopen(id).await
    }

    async fn session_history(
        &self,
        id: &SessionId,
    ) -> Result<Vec<jojobot_domain::session::history::SessionChange>, SessionError> {
        if self.history_fails.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SessionError::Store(
                "the history of the run could not be read".into(),
            ));
        }
        self.inner.session_history(id).await
    }

    async fn set_key_hash(
        &self,
        id: &SessionId,
        hash: &str,
        trail: &jojobot_domain::session::KeyTrail,
    ) -> Result<(), SessionError> {
        let voiding = hash == jojobot_domain::session::KEY_VOID;
        let refusing = match voiding {
            true => self.void_fails.load(std::sync::atomic::Ordering::SeqCst),
            false => self.key_fails.load(std::sync::atomic::Ordering::SeqCst),
        };
        if !refusing {
            return self.inner.set_key_hash(id, hash, trail).await;
        }
        Err(SessionError::Store(
            "the key cell on the page could not be written".into(),
        ))
    }
}

/// **A session store that says how often the runs were read.** `sessions_of`
/// and `all_sessions` return every run they match, so how many times one boot
/// reaches for them is the difference between one read shared by the steps
/// that need it and the same question asked of the store again.
pub(crate) struct CountingSessions {
    inner: InMemorySessions,
    reads: std::sync::atomic::AtomicUsize,
    /// How many times every run on the board was asked for as summaries.
    board_summaries: std::sync::atomic::AtomicUsize,
    /// How many more reads of a bot's runs are answered before the store
    /// refuses them. A store that never refuses holds `usize::MAX`.
    reads_left: std::sync::atomic::AtomicUsize,
    /// How many times one run was asked for whole.
    run_reads: std::sync::atomic::AtomicUsize,
    /// How many times one run was asked for as its summary.
    summary_reads: std::sync::atomic::AtomicUsize,
    /// Whether a read of one run fails, as a store does that went away.
    runs_unreadable: std::sync::atomic::AtomicBool,
}

impl CountingSessions {
    pub(crate) fn new(inner: InMemorySessions) -> Self {
        CountingSessions {
            inner,
            reads: std::sync::atomic::AtomicUsize::new(0),
            board_summaries: std::sync::atomic::AtomicUsize::new(0),
            reads_left: std::sync::atomic::AtomicUsize::new(usize::MAX),
            run_reads: std::sync::atomic::AtomicUsize::new(0),
            summary_reads: std::sync::atomic::AtomicUsize::new(0),
            runs_unreadable: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// How many times one run has been read whole so far.
    pub(crate) fn run_reads(&self) -> usize {
        self.run_reads.load(std::sync::atomic::Ordering::Acquire)
    }

    /// How many times one run has been read as its summary so far.
    pub(crate) fn summary_reads(&self) -> usize {
        self.summary_reads
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Make every read of one run fail, or answer again.
    pub(crate) fn make_runs_unreadable(&self, unreadable: bool) {
        self.runs_unreadable
            .store(unreadable, std::sync::atomic::Ordering::Release);
    }

    /// Count one read of one run, whole or as a summary, and fail it when the
    /// store is made to.
    fn read_of_one_run(
        &self,
        counter: &std::sync::atomic::AtomicUsize,
    ) -> Result<(), SessionError> {
        counter.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        match self
            .runs_unreadable
            .load(std::sync::atomic::Ordering::Acquire)
        {
            true => Err(SessionError::Store("the run could not be read".into())),
            false => Ok(()),
        }
    }

    /// **Answer this many more reads of a bot's runs, then refuse every one**,
    /// the way a store that went away between two steps of one call does.
    pub(crate) fn refuse_runs_after(&self, reads: usize) {
        self.reads_left
            .store(reads, std::sync::atomic::Ordering::Release);
    }

    /// The store the fixtures stage runs in; staging is not counted by the
    /// reads below, which a test takes either side of the call it measures.
    pub(crate) fn store(&self) -> &InMemorySessions {
        &self.inner
    }

    /// How many whole-run reads there have been so far.
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::Acquire)
    }

    /// How many times every run on the board has been read as summaries, so far.
    /// A read that answers for one bot, one run or the count of runs does not
    /// move it.
    pub(crate) fn board_summaries(&self) -> usize {
        self.board_summaries
            .load(std::sync::atomic::Ordering::Acquire)
    }

    fn counted(&self, runs: Vec<Session>) -> Vec<Session> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        runs
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = inner)]
impl Sessions for CountingSessions {
    async fn sessions_of(&self, bot: &EntityId) -> Result<Vec<Session>, SessionError> {
        let answered = self.reads_left.fetch_update(
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
            |left| match left {
                usize::MAX => Some(left),
                0 => None,
                left => Some(left - 1),
            },
        );
        if answered.is_err() {
            return Err(SessionError::Store("the runs could not be read".into()));
        }
        self.inner.sessions_of(bot).await.map(|r| self.counted(r))
    }
    async fn summaries_of(
        &self,
        bot: &EntityId,
    ) -> Result<Vec<jojobot_domain::session::SessionSummary>, SessionError> {
        let runs = self.sessions_of(bot).await?;
        let histories = self.scan_session_history().await?;
        Ok(jojobot_domain::session::summaries_with(&runs, &histories))
    }
    async fn all_summaries(
        &self,
    ) -> Result<Vec<jojobot_domain::session::SessionSummary>, SessionError> {
        self.board_summaries
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.inner.all_summaries().await
    }
    /// **The default, spelled out**: a store with no cheaper query answers when
    /// runs began from its summaries. Left to the forward, this double would skip
    /// the read it counts and the fault it injects there, and a caller that asks
    /// only when runs began would read a store that cannot be read.
    async fn run_starts(
        &self,
        bot: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::RunStart>, SessionError> {
        let runs = match bot {
            Some(bot) => self.summaries_of(bot).await?,
            None => self.all_summaries().await?,
        };
        Ok(runs
            .iter()
            .map(jojobot_domain::session::RunStart::of)
            .collect())
    }
    /// Forwarded, as the layers over a real store forward them: left to the
    /// default, this double would answer from the whole board and count it.
    async fn summary_of(
        &self,
        id: &SessionId,
    ) -> Result<Option<jojobot_domain::session::SessionSummary>, SessionError> {
        self.read_of_one_run(&self.summary_reads)?;
        self.inner.summary_of(id).await
    }
    async fn all_sessions(&self) -> Result<Vec<Session>, SessionError> {
        self.inner.all_sessions().await.map(|r| self.counted(r))
    }
    async fn read_session(&self, id: &SessionId) -> Result<Session, SessionError> {
        self.read_of_one_run(&self.run_reads)?;
        self.inner.read_session(id).await
    }
}

/// **A session store whose `append` fails** — the earlier half of a journal
/// call, and the one whose failure cannot say whether the write landed.
pub(crate) struct RefusingAppend(pub(crate) InMemorySessions);

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = 0)]
impl Sessions for RefusingAppend {
    async fn append(&self, _: &SessionId, _: NewEntry) -> Result<JournalEntry, SessionError> {
        Err(SessionError::Store(
            "the entry row on the page could not be written".into(),
        ))
    }
}

/// A session store that hands the runtime a chance to run the other task at
/// every call — what an HTTP round trip does, and what the in-memory fake
/// never does on its own.
///
/// **Without this the concurrency cases below prove nothing**: a fake that
/// never yields runs one whole verb before the other starts, so the two
/// futures never interleave and the race under test cannot happen.
pub(crate) struct Yielding(pub(crate) Arc<InMemorySessions>);

/// A handler whose session store yields at every call — see [`Yielding`].
pub(crate) fn racing(store: Arc<InMemorySessions>) -> Jojobot {
    let served = crate::harness::Served::bare();
    Jojobot::new(
        crate::harness::Served::bare().ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        Arc::new(Yielding(store)),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads)
    .with_writes(served.writes)
}

/// `SessionState::Abandoned`, spelled once so the assertion above reads.
pub(crate) fn mailbox_state_abandoned() -> SessionState {
    SessionState::Abandoned
}

impl NoAffinity {
    pub(crate) fn new() -> Self {
        let served = crate::harness::Served::bare();
        NoAffinity {
            mailboxes: served.mail.clone(),
            served,
            sessions: Arc::new(InMemorySessions::new()),
            teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            registry: crate::harness::seeded_registry(),
        }
    }

    /// One tool call, on a connection that has never seen another.
    pub(crate) fn call(&self) -> Jojobot {
        Jojobot::new(
            self.served.ports(),
            Arc::new(SpySearch::default()),
            self.mailboxes.clone(),
            self.sessions.clone(),
            self.teachings.clone(),
            // **The one thing a reconnect must NOT rebuild.** A handle is
            // an address across connections or it is nothing.
            self.registry.clone(),
        )
        .with_reads(self.served.reads.clone())
        .with_writes(self.served.writes.clone())
    }
}

impl RefusingClose {
    pub(crate) fn new() -> Self {
        RefusingClose {
            inner: InMemorySessions::new(),
            refuse: std::sync::atomic::AtomicBool::new(true),
        }
    }
    pub(crate) fn allow_close(&self) {
        self.refuse
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = inner)]
impl Sessions for RefusingClose {
    async fn close(&self, id: &SessionId, to: SessionState) -> Result<Session, SessionError> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SessionError::Store("the close failed in flight".into()));
        }
        self.inner.close(id, to).await
    }
    async fn close_displaced(
        &self,
        id: &SessionId,
        by: &jojobot_domain::session::Sid,
    ) -> Result<Session, SessionError> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(SessionError::Store("the close failed in flight".into()));
        }
        self.inner.close_displaced(id, by).await
    }
}

impl Yielding {
    pub(crate) async fn pause(&self) {
        tokio::task::yield_now().await;
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_sessions, via = 0)]
impl Sessions for Yielding {
    async fn sessions_of(&self, bot: &EntityId) -> Result<Vec<Session>, SessionError> {
        self.pause().await;
        self.0.sessions_of(bot).await
    }
    async fn read_session(&self, id: &SessionId) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.read_session(id).await
    }
    /// **Yields on both sides of the write, because reality does.** A real
    /// `begin` is a round trip: the card exists on the board the moment the
    /// server commits it, and the caller learns its id only when the
    /// response comes back. A double that suspends only on the way in never
    /// makes the board observable without its registry entry, which is the
    /// one interleaving worth being hostile about here.
    async fn begin(&self, new: NewSession) -> Result<Session, SessionError> {
        self.pause().await;
        let begun = self.0.begin(new).await;
        self.pause().await;
        begun
    }
    async fn append(&self, id: &SessionId, entry: NewEntry) -> Result<JournalEntry, SessionError> {
        self.pause().await;
        self.0.append(id, entry).await
    }
    async fn amend_last(&self, id: &SessionId, text: &str) -> Result<JournalEntry, SessionError> {
        self.pause().await;
        self.0.amend_last(id, text).await
    }
    async fn amend_beat(
        &self,
        id: &SessionId,
        entry: &EntryId,
        text: &str,
        at: jiff::Timestamp,
    ) -> Result<JournalEntry, SessionError> {
        self.pause().await;
        self.0.amend_beat(id, entry, text, at).await
    }
    async fn set_focus(&self, id: &SessionId, focus: &str) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.set_focus(id, focus).await
    }
    async fn set_timezone(
        &self,
        id: &SessionId,
        timezone: Option<&str>,
    ) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.set_timezone(id, timezone).await
    }
    async fn set_stated_day(
        &self,
        id: &SessionId,
        day: Option<jiff::civil::Date>,
    ) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.set_stated_day(id, day).await
    }

    async fn close(&self, id: &SessionId, to: SessionState) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.close(id, to).await
    }
    async fn close_displaced(
        &self,
        id: &SessionId,
        by: &jojobot_domain::session::Sid,
    ) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.close_displaced(id, by).await
    }
    async fn add_served(
        &self,
        id: &SessionId,
        chars: u64,
        day: jiff::civil::Date,
    ) -> Result<(), SessionError> {
        self.pause().await;
        self.0.add_served(id, chars, day).await
    }
    async fn reset_served(&self, id: &SessionId) -> Result<(), SessionError> {
        self.pause().await;
        self.0.reset_served(id).await
    }
    async fn reopen(&self, id: &SessionId) -> Result<Session, SessionError> {
        self.pause().await;
        self.0.reopen(id).await
    }
}

/// **A role's lease moment as it would stand `minutes` after its last renewal**, written the
/// way time would have left it, on the role's own object. A write inside the renewal age
/// renews nothing, so a case about a renewal ages the lease first.
pub(crate) fn age_role_lease(served: &Served, role: &str, minutes: i64) {
    let moment = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(minutes);
    served.fields_past_the_guard(
        &format!("role:{role}"),
        &[(
            jojobot_domain::session::ROLE_CLAIMED_AT,
            &moment.to_string(),
        )],
    );
}

/// **What a [`FaultsAppendsNaming`] store does to an append that names its handle.**
pub(crate) enum Fault {
    /// Refuse it.
    Refuse,
    /// Let the first `allowed` through, counting them in `seen`, and refuse every one after:
    /// a store that takes some of a call's writes and stops, as a lost connection leaves it.
    RefuseAfter {
        allowed: usize,
        seen: Arc<std::sync::atomic::AtomicUsize>,
    },
    /// Count it in `entered`, then wait for `wait` before it goes through: a write that
    /// waits behind another, as behind a merge.
    Hold {
        wait: Arc<
            dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
                + Send
                + Sync,
        >,
        entered: Arc<std::sync::atomic::AtomicUsize>,
    },
}

/// **A log store that faults an append naming one handle, while a case arms it.** Every
/// other append goes through to the in-memory log beneath. A batch is read back through
/// the codec, so the fault is scoped to the writes of one thing: the claim of a role and
/// the release of a run are batches too, and a fault on every append would stop them
/// before the case reached the write it is about. **A thing is named in the log by a badge,
/// not by its handle**: the store notes each binding of a handle to a badge as the append
/// passes, and the fault matches the badge.
pub(crate) struct FaultsAppendsNaming {
    inner: jojobot_domain::log::testing::InMemoryLog,
    armed: Mutex<Option<(String, Fault)>>,
    badges: Mutex<std::collections::BTreeMap<String, String>>,
}

impl FaultsAppendsNaming {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: jojobot_domain::log::testing::InMemoryLog::default(),
            armed: Mutex::new(None),
            badges: Mutex::new(Default::default()),
        })
    }

    /// Fault every append from now on whose events name `handle`.
    pub(crate) fn arm(&self, handle: &str, fault: Fault) {
        *self.armed.lock().expect("the fault is not poisoned") = Some((handle.to_string(), fault));
    }

    /// Take the first `allowed` appends naming `handle` from now on and refuse every one
    /// after them.
    pub(crate) fn refuse_after(&self, handle: &str, allowed: usize) {
        self.arm(
            handle,
            Fault::RefuseAfter {
                allowed,
                seen: Default::default(),
            },
        );
    }

    /// Let appends through again.
    pub(crate) fn lift(&self) {
        *self.armed.lock().expect("the fault is not poisoned") = None;
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::LogStore for FaultsAppendsNaming {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.inner.validity().await
    }
    async fn append(
        &self,
        expected_head: jojobot_domain::log::Position,
        batch: &jojobot_domain::log::SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        let events: Vec<_> = batch
            .members()
            .iter()
            .filter_map(|member| jojobot_adapters::claims_log::codec::decode(member).ok())
            .collect();
        {
            let mut badges = self.badges.lock().expect("the badges are not poisoned");
            for event in &events {
                if let jojobot_domain::log::claims::ClaimEvent::AddressBound { object, address } =
                    &event.payload
                {
                    badges.insert(address.clone(), object.0.clone());
                }
            }
        }
        let hit = {
            let armed = self.armed.lock().expect("the fault is not poisoned");
            armed.as_ref().and_then(|(handle, fault)| {
                let badge = self
                    .badges
                    .lock()
                    .expect("the badges are not poisoned")
                    .get(handle)
                    .cloned()
                    .unwrap_or_else(|| panic!("no append bound {handle} to a badge"));
                let needle = format!("ObjectId({badge:?})");
                events
                    .iter()
                    .any(|event| format!("{:?}", event.payload).contains(&needle))
                    .then_some(())
                    .and_then(|()| match fault {
                        Fault::Refuse => Some(None),
                        Fault::RefuseAfter { allowed, seen } => {
                            let before = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            (before >= *allowed).then_some(None)
                        }
                        Fault::Hold { wait, entered } => {
                            Some(Some((wait.clone(), entered.clone())))
                        }
                    })
            })
        };
        match hit {
            None => {}
            Some(None) => {
                return Err(jojobot_domain::log::LogError::Store(
                    "the append was refused".into(),
                ));
            }
            Some(Some((wait, entered))) => {
                entered.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                wait().await;
            }
        }
        self.inner.append(expected_head, batch).await
    }
    async fn read_from(
        &self,
        position: jojobot_domain::log::Position,
        bound: usize,
    ) -> Result<Vec<jojobot_domain::log::SealedBatch>, jojobot_domain::log::LogError> {
        self.inner.read_from(position, bound).await
    }
    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        self.inner.load_snapshot().await
    }
    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.store_snapshot(snapshot).await
    }
}

/// **A world over a log store the case wraps**, declaring the shipped kinds and no keys
/// for them, as [`Served::bare`] does. The boot goes through the store too.
// TEMPORARY(9.3.6) `q-935-s6-migrate-mcp`: this goes when the harness has a constructor that
// serves a world over a log store of the case's own (`Served::over` wraps the write port).
pub(crate) fn served_over_store(store: Arc<dyn jojobot_domain::log::LogStore>) -> Served {
    use jojobot_adapters::testing::log_harness::LogHarness;
    let harness = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for the boot")
                    .block_on(LogHarness::boot_over_store_at(
                        jojobot_domain::clock::Clock::Real,
                        store,
                        &jojobot_domain::memory::owned::Provisions::default(),
                        &[],
                    ))
            })
            .join()
            .expect("the boot of the served stack does not panic")
    });
    Served::of(harness)
}

/// **The plain handler over a log store the case wraps**: the world declares the shipped
/// kinds and no keys for them, as [`Served::bare`] does.
pub(crate) fn handler_over_store(store: Arc<dyn jojobot_domain::log::LogStore>) -> Jojobot {
    let served = served_over_store(store);
    Jojobot::new(
        crate::harness::Served::plain().ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        Arc::new(InMemorySessions::new()),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    )
    .with_reads(served.reads)
    .with_writes(served.writes)
}

/// **A run put straight onto the sessions log**, in the shape a start leaves: the run, its
/// card and its bot, with the bot read off the claims the handler's world holds. The fixture
/// puts a run in whatever state and age a case needs without paying for a boot. The name
/// serves as the run's name and its card id, as a run a boot minted has them.
pub(crate) async fn seed_run(
    jojobot: &Jojobot,
    bot: &str,
    name: &str,
    focus: &str,
    started_at: jiff::Timestamp,
) -> jojobot_domain::log::RunId {
    use jojobot_domain::log::sessions::{Started, prepare_start};
    use jojobot_domain::log::{LogError, RunId, SessionCardId, command::Prepared};
    let (handle, name, focus) = (format!("bot:{bot}"), name.to_string(), focus.to_string());
    jojobot
        .session_log
        .execute(
            None,
            started_at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let owner = view
                    .claims
                    .resolve(&handle)
                    .cloned()
                    .ok_or_else(|| LogError::Refused(format!("the world holds no {handle}")))?;
                let prepared = prepare_start(
                    view.sessions,
                    Started {
                        run: RunId(name.clone()),
                        card: SessionCardId(name),
                        bot: owner,
                        focus,
                        started_at,
                        timezone: None,
                        started_on: None,
                    },
                )
                .map_err(|e| LogError::Refused(e.to_string()))?;
                Ok::<_, LogError>(Prepared {
                    events: prepared.events,
                    answer: (prepared.answer, "seeded run".to_string()),
                })
            },
        )
        .await
        .expect("the run is seeded")
}

/// **A seeded run closed in the state a case needs**, at `at`.
pub(crate) async fn close_seeded(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    to: SessionState,
    at: jiff::Timestamp,
) {
    use jojobot_domain::log::{LogError, command::Prepared};
    let run = run.clone();
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let prepared =
                    jojobot_domain::log::sessions::prepare_close(view.sessions, &run, to, None, at)
                        .map_err(|e| LogError::Refused(e.to_string()))?;
                Ok::<_, LogError>(Prepared {
                    events: prepared.events,
                    answer: ((), "closed seeded run".to_string()),
                })
            },
        )
        .await
        .expect("the run is closed");
}

/// **An imported change row that could not be read**, kept on a seeded run as an import
/// leaves it.
pub(crate) async fn seed_unreadable(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    why: &str,
    at: jiff::Timestamp,
) {
    use jojobot_domain::log::{LogError, command::Prepared};
    let observed = jojobot_domain::log::sessions::Unreadable {
        run: run.clone(),
        ordinal: 1,
        at: None,
        raw: Vec::new(),
        why: why.to_string(),
    };
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |_| {
                Ok::<_, LogError>(Prepared {
                    events: vec![
                        jojobot_domain::log::sessions::SessionEvent::UnreadableSessionImported(
                            observed,
                        ),
                    ],
                    answer: ((), "unreadable import".to_string()),
                })
            },
        )
        .await
        .expect("the unreadable row is kept");
}

/// **A beat put straight onto the log for the run a handle opens**, as a journal call leaves
/// it: the run is seeded under the name the registry holds for the handle when the log has
/// none, and the answer carries the run it landed in, as `journal` does.
pub(crate) async fn seeded_journal_entry(
    jojobot: &Jojobot,
    sid: &str,
    entry: &str,
) -> serde_json::Value {
    seeded_journal(jojobot, sid, entry, None).await
}

/// [`seeded_journal_entry`] with the focus the call sets: the first one is what the run
/// begins on, and each later one is a change of focus.
pub(crate) async fn seeded_journal(
    jojobot: &Jojobot,
    sid: &str,
    entry: &str,
    focus: Option<&str>,
) -> serde_json::Value {
    use jojobot_domain::log::{LogError, RunId, command::Prepared};
    let held = jojobot
        .registry
        .lookup_key(sid)
        .expect("the registry holds the handle");
    let (bot, name) = (held.bot.0.clone(), held.name.0.clone());
    let at = jiff::Timestamp::now();
    // A run belongs to a bot the claims hold, so the fixture stands the bot up when the case
    // never did.
    let known = jojobot
        .session_log
        .read(|view| view.claims.resolve(&bot).is_some())
        .expect("the State is lent");
    if !known {
        crate::memory::testing::ensure(jojobot, &bot).await;
    }
    // A run with no focus of its own begins on what its first entry says.
    let began_on: String = focus.unwrap_or(entry).chars().take(200).collect();
    seed_run(
        jojobot,
        bot.strip_prefix("bot:").unwrap_or(&bot),
        &name,
        &began_on,
        at,
    )
    .await;
    let (run, text) = (RunId(name.clone()), entry.to_string());
    let focus = focus.map(str::to_string);
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                use jojobot_domain::log::sessions as reads;
                let refuse =
                    |e: jojobot_domain::session::SessionError| LogError::Refused(e.to_string());
                let mut events = Vec::new();
                if let Some(focus) = &focus {
                    events.extend(
                        reads::prepare_focus(view.sessions, &run, focus, at)
                            .map_err(refuse)?
                            .events,
                    );
                }
                let held = reads::session(view.sessions, &run)
                    .map_err(refuse)?
                    .entries
                    .len();
                events.extend(
                    reads::prepare_append(
                        view.sessions,
                        &run,
                        jojobot_domain::session::EntryId(format!("e{}", held + 1)),
                        jojobot_domain::session::NewEntry::manual(text, at, None),
                    )
                    .map_err(refuse)?
                    .events,
                );
                Ok::<_, LogError>(Prepared {
                    events,
                    answer: ((), "seeded beat".to_string()),
                })
            },
        )
        .await
        .expect("the beat is seeded");
    serde_json::json!({ "session": name })
}

/// **The newest entry of the run a handle opens, amended** on the log.
pub(crate) async fn seeded_amend(jojobot: &Jojobot, sid: &str, entry: &str) {
    use jojobot_domain::log::{LogError, RunId, command::Prepared};
    let name = jojobot
        .registry
        .lookup_key(sid)
        .expect("the registry holds the handle")
        .name
        .0;
    let (run, text) = (RunId(name), entry.to_string());
    let at = jiff::Timestamp::now();
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let prepared = jojobot_domain::log::sessions::prepare_amend_last(
                    view.sessions,
                    &run,
                    &text,
                    at,
                )
                .map_err(|e| LogError::Refused(e.to_string()))?;
                Ok::<_, LogError>(Prepared {
                    events: prepared.events,
                    answer: ((), "amended seeded beat".to_string()),
                })
            },
        )
        .await
        .expect("the beat is amended");
}

/// **The run a handle opens, given a key and then wrapped**, on the log: the wrap retires the
/// key, which is the change a run's key history shows.
pub(crate) async fn seeded_wrap(jojobot: &Jojobot, sid: &str) {
    use jojobot_domain::log::sessions::{IssueKey, Verifier, prepare_close, prepare_issue_key};
    use jojobot_domain::log::{LogError, RunId, command::Prepared};
    let held = jojobot
        .registry
        .lookup_key(sid)
        .expect("the registry holds the handle");
    let run = RunId(held.name.0.clone());
    let at = jiff::Timestamp::now();
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let refuse =
                    |e: jojobot_domain::session::SessionError| LogError::Refused(e.to_string());
                let bot = jojobot_domain::log::sessions::session(view.sessions, &run)
                    .map_err(refuse)?
                    .bot;
                let mut events = prepare_issue_key(
                    view.sessions,
                    IssueKey {
                        run: run.clone(),
                        bot,
                        verifier: Verifier::try_from("1".repeat(64)).expect("a lowercase hash"),
                        minted_at: at,
                        timezone: None,
                        day: None,
                    },
                )
                .map_err(refuse)?
                .events;
                events.extend(
                    prepare_close(
                        view.sessions,
                        &run,
                        jojobot_domain::session::SessionState::Wrapped,
                        None,
                        at,
                    )
                    .map_err(refuse)?
                    .events,
                );
                Ok::<_, LogError>(Prepared {
                    events,
                    answer: ((), "wrapped seeded run".to_string()),
                })
            },
        )
        .await
        .expect("the run is wrapped");
}

/// **A key issued on the log for a run**, as a boot leaves it: the run is a card already when
/// it has written, and has none yet when it has not. `hash` is the key's hash, never the key.
pub(crate) async fn seed_key(jojobot: &Jojobot, bot: &str, run: &str, hash: &str) {
    use jojobot_domain::log::sessions::{IssueKey, Verifier, prepare_issue_key};
    use jojobot_domain::log::{LogError, RunId, command::Prepared};
    let (handle, run, hash) = (
        format!("bot:{bot}"),
        RunId(run.to_string()),
        hash.to_string(),
    );
    let at = jiff::Timestamp::now();
    jojobot
        .session_log
        .execute(
            None,
            at,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let owner = view
                    .claims
                    .resolve(&handle)
                    .cloned()
                    .ok_or_else(|| LogError::Refused(format!("the world holds no {handle}")))?;
                let prepared = prepare_issue_key(
                    view.sessions,
                    IssueKey {
                        run,
                        bot: owner,
                        verifier: Verifier::try_from(hash).expect("a lowercase hash"),
                        minted_at: at,
                        timezone: Some("America/Toronto".to_string()),
                        day: None,
                    },
                )
                .map_err(|e| LogError::Refused(e.to_string()))?;
                Ok::<_, LogError>(Prepared {
                    events: prepared.events,
                    answer: ((), "seeded key".to_string()),
                })
            },
        )
        .await
        .expect("the key is issued");
}
