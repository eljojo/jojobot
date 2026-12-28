//! **Sessions' test fixtures** — the bots a test boots, the runs it leaves in
//! particular states, and the stores that misbehave on purpose.
//!
//! Named for the context they belong to, mirroring `jojobot_domain::session::
//! testing`. What builds a handler — including one already booted as somebody —
//! lives in [`crate::harness`]: an identity is every context's business, not
//! this one's.

use super::*;
use crate::harness::*;
use jojobot_adapters::testing::log_harness::LogHarness;
use serde_json::json;

use jojobot_domain::log::sessions::testing::Begin;
use jojobot_domain::log::sessions::{Change, SessionEvent, Verifier, Window};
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
    let held = jojobot.run_called(card.as_str()).expect("the card is held");
    assert_eq!(held.bot, EntityId::new(EntityKind::BOT, bot));
    let key = jojobot_domain::session::mint_key();
    let runs = runs(jojobot);
    // Given at its last beat, so that taking the key says nothing new about the run.
    let at = runs
        .ask(|view| view.sessions.run(&held.run.0).map(|run| run.last_beat()))
        .unwrap_or_else(jiff::Timestamp::now);
    on_a_runtime(runs.key(&held.run.0, &key, at));
    key
}

/// A handler over a fresh world, and the world beside it, so a caller can provision below the
/// surface.
pub(crate) fn with_sessions_port_and_memory() -> (Jojobot, crate::harness::Served) {
    let served = crate::harness::Served::bare();
    (handler_on(&served), served)
}

/// A handler over a fresh world.
pub(crate) fn with_sessions() -> Jojobot {
    connection(crate::harness::Served::bare())
}

/// A second connection to the same worlds — what a reconnect or a device hop
/// builds. The binding is per handler, so this is the only way to test that
/// resuming reads the board rather than remembering anything.
pub(crate) fn connection(served: crate::harness::Served) -> Jojobot {
    connection_sharing(served, crate::harness::seeded_registry())
}

/// The same, over a registry the caller keeps — what two connections of one
/// PROCESS share, and the only way a handle outlives the connection it was
/// handed to.
pub(crate) fn connection_sharing(
    served: crate::harness::Served,
    registry: Arc<sid::SessionRegistry>,
) -> Jojobot {
    handler_on_registry(&served, registry)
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
    pub(crate) teachings: Arc<jojobot_domain::teaching::testing::InMemoryTeachings>,
    /// Process-wide, exactly as it is in production: the connections come
    /// and go, the handles this process issued do not.
    pub(crate) registry: Arc<sid::SessionRegistry>,
}

/// **The bot a handle opens, stood up in the claims** when the case never did: a run belongs to
/// a bot the claims hold.
pub(crate) async fn stand_up_the_bot_of(jojobot: &Jojobot, sid: &str) {
    let Some(held) = jojobot.run_opened(sid) else {
        return;
    };
    let bot = held.bot.0.clone();
    let known = jojobot
        .seen(|view| view.claims.resolve(&bot).is_some())
        .expect("the State is lent");
    if !known {
        stand_up_bot(jojobot, &bot).await;
    }
}

/// **A bot put straight into the claims**, by the writes the handler holds and not by a verb, so
/// no beat of the fixture lands on a run beside the entries a case counts.
pub(crate) async fn stand_up_bot(jojobot: &Jojobot, bot: &str) {
    let handle = EntityId(bot.to_string());
    let name = handle.slug().to_string();
    let new = jojobot_domain::memory::NewEntity::new(handle.clone(), &name, "the fixture roster");
    let _ = made_by_its_handle(&jojobot.counting, &handle, jojobot.writes.add_entity(new)).await;
}

pub(crate) async fn journal_entry(jojobot: &Jojobot, sid: &str, entry: &str) -> serde_json::Value {
    stand_up_the_bot_of(jojobot, sid).await;
    let result = jojobot
        .call("journal", json!({"entry": entry,"sid": sid}))
        .await
        .expect("journal call ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// **A handler whose sessions door refuses to close a run until told not to** — the transient
/// failure a wrap is most likely to meet, and the only one that leaves its story already told.
/// Returns the handler, the wrapper that refuses, the world and the handle a boot as `gamma`
/// hands back.
pub(crate) async fn refusing_close_on_the_log() -> (
    Jojobot,
    Arc<crate::session::faults::SessionFaults>,
    crate::harness::Served,
    String,
) {
    let (jojobot, served) = with_sessions_port_and_memory();
    let (jojobot, faults) = crate::session::faults::SessionFaults::over(&served, jojobot);
    make_bot(&jojobot, "gamma").await;
    let sid = booted(&jojobot, "gamma").await;
    faults.refuse(crate::session::faults::closes);
    (jojobot, faults, served, sid)
}

impl NoAffinity {
    pub(crate) fn new() -> Self {
        let served = crate::harness::Served::bare();
        NoAffinity {
            served,
            teachings: Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
            registry: crate::harness::seeded_registry(),
        }
    }

    /// One tool call, on a connection that has never seen another.
    pub(crate) fn call(&self) -> Jojobot {
        Jojobot::new(
            self.served.ports(),
            self.teachings.clone(),
            // **The one thing a reconnect must NOT rebuild.** A handle is
            // an address across connections or it is nothing.
            self.registry.clone(),
        )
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
    /// Set `reached`, then panic inside the append: a write that dies under its handler.
    Panic {
        reached: Arc<std::sync::atomic::AtomicBool>,
    },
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
                        Fault::Panic { reached } => {
                            reached.store(true, std::sync::atomic::Ordering::SeqCst);
                            panic!("SERVED-HANDLER-PANIC")
                        }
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

/// **The plain handler over a log store the case wraps**: the world declares the shipped
/// kinds and no keys for them, as [`Served::bare`] does.
pub(crate) async fn handler_over_store(store: Arc<dyn jojobot_domain::log::LogStore>) -> Jojobot {
    handler_on(&Served::of(LogHarness::bare_over_store(store).await))
}

/// **A run put straight onto the sessions log**, in the shape a start leaves: the run, its
/// card and its bot, with the bot read off the claims the handler's world holds. The fixture
/// puts a run in whatever state and age a case needs without paying for a boot. The name
/// serves as the run's name and its card id, as a run a boot minted has them. A run that
/// already wrote under this name is the run, and stays as its own writes left it.
pub(crate) async fn seed_run(
    jojobot: &Jojobot,
    bot: &str,
    name: &str,
    focus: &str,
    started_at: jiff::Timestamp,
) -> jojobot_domain::log::RunId {
    let run = jojobot_domain::log::RunId(name.to_string());
    let runs = runs(jojobot);
    if runs.ask(|view| view.sessions.run(name).is_some_and(|held| held.wrote)) {
        return run;
    }
    runs.begin(Begin {
        run: run.clone(),
        bot: EntityId(format!("bot:{bot}")),
        focus: focus.to_string(),
        started_at,
        timezone: None,
        started_on: None,
        charter_told: None,
    })
    .await;
    run
}

/// **A seeded run closed in the state a case needs**, at `at`.
pub(crate) async fn close_seeded(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    to: SessionState,
    at: jiff::Timestamp,
) {
    let change = Change::State {
        state: to,
        by: None,
        displaced_by: None,
    };
    let run = run.clone();
    runs(jojobot)
        .put(move |_, _| vec![SessionEvent::SessionChanged { run, change, at }])
        .await;
}

/// **An imported change row that could not be read**, kept on a seeded run as an import
/// leaves it.
pub(crate) async fn seed_unreadable(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    why: &str,
    at: jiff::Timestamp,
) {
    let observed = jojobot_domain::log::sessions::Unreadable {
        run: run.clone(),
        ordinal: 1,
        at: None,
        raw: Vec::new(),
        why: why.to_string(),
    };
    let _ = at;
    runs(jojobot)
        .put(move |_, _| vec![SessionEvent::UnreadableSessionImported(observed)])
        .await;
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
    let held = jojobot
        .run_opened(sid)
        .expect("the registry holds the handle");
    let (bot, name) = (held.bot.0.clone(), held.sid.0.clone());
    let at = jiff::Timestamp::now();
    // A run belongs to a bot the claims hold, so the fixture stands the bot up when the case
    // never did.
    let known = jojobot
        .seen(|view| view.claims.resolve(&bot).is_some())
        .expect("the State is lent");
    if !known {
        stand_up_bot(jojobot, &bot).await;
    }
    // A run with no focus of its own begins on what its first entry says.
    let began_on: String = focus.unwrap_or(entry).chars().take(200).collect();
    let run = seed_run(
        jojobot,
        bot.strip_prefix("bot:").unwrap_or(&bot),
        &name,
        &began_on,
        at,
    )
    .await;
    if let Some(focus) = focus {
        let change = Change::Focus(focus.to_string());
        let run = run.clone();
        runs(jojobot)
            .put(move |_, _| vec![SessionEvent::SessionChanged { run, change, at }])
            .await;
    }
    runs(jojobot).say(&run.0, entry, at).await;
    serde_json::json!({ "session": name })
}

/// **The newest entry of the run a handle opens, amended** on the log.
pub(crate) async fn seeded_amend(jojobot: &Jojobot, sid: &str, entry: &str) {
    let held = jojobot
        .run_opened(sid)
        .expect("the registry holds the handle");
    let (run, text, at) = (
        jojobot_domain::log::RunId(held.sid.0),
        entry.to_string(),
        jiff::Timestamp::now(),
    );
    runs(jojobot)
        .put(move |runs, _| {
            let held = runs.run(&run.0).expect("the run is held");
            let newest = held.entries.last().expect("the run has an entry");
            vec![SessionEvent::JournalEntryRevised {
                entry: newest.id.clone(),
                wording_ordinal: newest.wording + 1,
                text,
                touched: None,
                at,
                run,
            }]
        })
        .await;
}

/// **The run a handle opens, wrapped**, on the log: the wrap retires the key, which is the change a
/// run's key history shows.
pub(crate) async fn seeded_wrap(jojobot: &Jojobot, sid: &str) {
    let held = jojobot.run_opened(sid).expect("the key opens a run");
    close_seeded(
        jojobot,
        &held.run,
        SessionState::Wrapped,
        jiff::Timestamp::now(),
    )
    .await;
}

/// **A beat on a run at the moment a case chose**, not now: the cases that order runs by what
/// they wrote need it. The entry takes the next free id.
pub(crate) async fn seed_append(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    text: &str,
    at: jiff::Timestamp,
) {
    runs(jojobot).say(&run.0, text, at).await;
}

/// [`seed_append`] for an entry a case builds whole: a closing entry, or one that carries the
/// focus a wrap recorded.
pub(crate) async fn seed_entry(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    entry: jojobot_domain::session::JournalEntry,
) {
    let run = run.clone();
    runs(jojobot)
        .put(move |runs, _| {
            let ordinal = runs.run(&run.0).expect("the run is held").entries.len() as u64 + 1;
            vec![SessionEvent::JournalEntryWritten {
                entry: jojobot_domain::session::EntryId(format!("e{ordinal}")),
                ordinal,
                at: entry.at,
                on: entry.on,
                text: entry.text,
                beat: entry.beat,
                closing: entry.closing,
                closing_focus: entry.closing_focus,
                run,
            }]
        })
        .await;
}

/// **A wrapped run's wrap window**, offered with `code` and, when `open`, used. The log holds
/// the hash of a code, so the case keeps the code it submits. The run must be wrapped and the
/// window not yet past its two hours at `at`.
pub(crate) async fn seed_window(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    code: &str,
    open: bool,
    at: jiff::Timestamp,
) {
    let verifier = Verifier::of(code);
    let mut windows = vec![Window::Offered(verifier.clone())];
    if open {
        windows.push(Window::Open(verifier));
    }
    // One write for each step, as the verbs make them: the Offered state is what admits Open.
    for window in windows {
        let run = run.clone();
        let change = Change::WrapWindow(window);
        runs(jojobot)
            .put(move |_, _| vec![SessionEvent::SessionChanged { run, change, at }])
            .await;
    }
}

/// **A run whose key was taken away**: a key issued and retired by the wrap that took it, so
/// the run holds none and its trail says it was wrapped. The run must exist.
pub(crate) async fn seed_key_taken(
    jojobot: &Jojobot,
    run: &jojobot_domain::log::RunId,
    at: jiff::Timestamp,
) {
    let verifier = Verifier::of("a key that a wrap took");
    let (issued_to, issuing) = (run.clone(), verifier.clone());
    runs(jojobot)
        .put(move |runs, _| {
            let bot = runs.run(&issued_to.0).expect("the run is held").bot.clone();
            vec![SessionEvent::SessionKeyIssued {
                run: issued_to,
                bot,
                verifier: issuing,
                minted_at: at,
            }]
        })
        .await;
    let run = run.clone();
    runs(jojobot)
        .put(move |_, _| {
            vec![SessionEvent::SessionKeyRetired {
                run,
                verifier,
                by: jojobot_domain::session::RetiredBy::Wrapped,
                at,
                replaced_by: None,
            }]
        })
        .await;
}

/// **Every run of a bot the log holds**, newest start first, as the reads give them.
pub(crate) fn runs_of(jojobot: &Jojobot, bot: &str) -> Vec<jojobot_domain::log::sessions::Run> {
    let handle = format!("bot:{bot}");
    runs(jojobot).ask(|view| {
        let owner = view
            .claims
            .resolve(&handle)
            .unwrap_or_else(|| panic!("the world holds no {handle}"));
        view.sessions.of(owner).into_iter().cloned().collect()
    })
}

/// **The run a name opens**, by the card or the stored handle the name is.
pub(crate) fn run_named(jojobot: &Jojobot, name: &str) -> jojobot_domain::log::sessions::Run {
    runs(jojobot)
        .ask(|view| view.sessions.run(name).cloned())
        .unwrap_or_else(|| panic!("the log holds no run named {name}"))
}

/// **A run that stopped `hours_ago` hours ago**: started then, closed abandoned, with no beat
/// after it, so it reads as that old.
pub(crate) async fn abandoned_seed(
    jojobot: &Jojobot,
    bot: &str,
    focus: &str,
    hours_ago: i64,
) -> jojobot_domain::log::RunId {
    let at = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours_ago);
    let run = seed_run(
        jojobot,
        bot,
        &format!("t{:03}", hours_ago.rem_euclid(1000)),
        focus,
        at,
    )
    .await;
    close_seeded(jojobot, &run, SessionState::Abandoned, at).await;
    run
}

/// **The hash of the key a run holds**, read from the log, or nothing for a run that holds none.
pub(crate) fn key_of(jojobot: &Jojobot, run: &str) -> Option<String> {
    runs(jojobot).ask(|view| {
        let held = view.sessions.run(run)?;
        held.key.as_ref().map(|key| key.as_str().to_string())
    })
}

/// **Each seed puts down what its name says**, read back through the reads a verb uses: a
/// beat at the moment given, a wrap window that is the hash of its code, and a key taken by a
/// wrap.
#[tokio::test]
async fn the_seeds_put_down_what_their_names_say() {
    let jojobot = with_sessions();
    make_bot(&jojobot, "gamma").await;
    let wrote = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1);
    let started = wrote - jiff::SignedDuration::from_hours(3);

    let wrapped = seed_run(&jojobot, "gamma", "t001", "the work", started).await;
    seed_append(&jojobot, &wrapped, "the last word", wrote).await;
    close_seeded(&jojobot, &wrapped, SessionState::Wrapped, wrote).await;
    seed_window(
        &jojobot,
        &wrapped,
        "wc-testtesttest",
        true,
        wrote + jiff::SignedDuration::from_mins(1),
    )
    .await;
    let run = run_named(&jojobot, "t001");
    assert_eq!(run.entries.len(), 1);
    assert_eq!(run.entries[0].text, "the last word");
    assert_eq!(
        run.entries[0].at, wrote,
        "the beat is at the moment the case gave"
    );
    let hash = Verifier::of("wc-testtesttest");
    assert_eq!(
        run.window,
        Window::Open(hash),
        "the log holds the hash of the code"
    );

    let keyless = seed_run(&jojobot, "gamma", "t002", "no key now", started).await;
    seed_key_taken(&jojobot, &keyless, wrote).await;
    let retired = run_named(&jojobot, "t002").ended;
    assert_eq!(
        retired.map(|(by, _)| by),
        Some(jojobot_domain::session::RetiredBy::Wrapped),
        "the key was taken by a wrap"
    );

    assert_eq!(runs_of(&jojobot, "gamma").len(), 2);
}

/// **A run an older build left, imported with no public name and no key**, then the import
/// completed: what a card written before handles were stored looks like on the log. The
/// world is one made by [`crate::harness::Served::before_the_sessions_import`], and the bot
/// is one of its claims.
pub(crate) async fn import_legacy_run(
    served: &crate::harness::Served,
    bot: &str,
    name: &str,
    focus: &str,
) {
    import_legacy_run_on_card(served, bot, name, name, focus).await;
}

/// **The same, with a card id of its own**: a card an older build wrote under an id that is not
/// the run's public name.
pub(crate) async fn import_legacy_run_on_card(
    served: &crate::harness::Served,
    bot: &str,
    name: &str,
    card: &str,
    focus: &str,
) {
    use jojobot_domain::log::sessions::{Imported, Started};
    use jojobot_domain::log::{RunId, SessionCardId};
    let (handle, name, card, focus) = (
        format!("bot:{bot}"),
        name.to_string(),
        card.to_string(),
        focus.to_string(),
    );
    let at = jiff::Timestamp::now();
    served
        .sessions
        .put(move |_, claims| {
            let owner = claims
                .resolve(&handle)
                .cloned()
                .unwrap_or_else(|| panic!("no {handle}"));
            let image = Imported {
                started: Started {
                    run: RunId(name),
                    card: SessionCardId(card),
                    bot: owner,
                    focus,
                    started_at: at,
                    timezone: None,
                    started_on: None,
                },
                stored_sid: None,
                state: SessionState::Active,
                agent: None,
                stated_day: None,
                window: Window::Closed,
                charter_told: None,
                displaced_by: None,
                key: None,
                entries: Vec::new(),
                history: Vec::new(),
                unreadable: Vec::new(),
                served_total: 0,
                served_days: Vec::new(),
            };
            vec![
                SessionEvent::SessionImported(Box::new(image)),
                SessionEvent::SessionsImportCompleted,
            ]
        })
        .await;
}

/// **A counting lane that writes nothing until it is settled**: the latest moment the lane's
/// contract lets a queued count land. A read or a reset that does not settle the lane first
/// meets the counts queued before it only afterwards.
pub(crate) struct HeldUntilSettled {
    inner: Arc<dyn jojobot_domain::usage::Counter>,
    calls: std::sync::Mutex<Vec<(jojobot_domain::usage::Call, jojobot_domain::usage::CountDay)>>,
    served: std::sync::Mutex<Vec<(String, u64, jojobot_domain::usage::CountDay)>>,
}

impl HeldUntilSettled {
    /// The handler's own lane, held.
    pub(crate) fn over(jojobot: &mut Jojobot) -> Arc<Self> {
        let held = Arc::new(Self {
            inner: jojobot.counting.clone(),
            calls: Default::default(),
            served: Default::default(),
        });
        jojobot.counting = held.clone();
        held
    }
}

#[async_trait::async_trait]
impl jojobot_domain::usage::Counter for HeldUntilSettled {
    fn count_call(&self, call: jojobot_domain::usage::Call, day: jojobot_domain::usage::CountDay) {
        self.calls.lock().expect("the calls").push((call, day));
    }

    fn add_served(&self, run: &str, chars: u64, day: jojobot_domain::usage::CountDay) {
        self.served
            .lock()
            .expect("the served")
            .push((run.to_string(), chars, day));
    }

    async fn settle(&self) {
        for (call, day) in std::mem::take(&mut *self.calls.lock().expect("the calls")) {
            self.inner.count_call(call, day);
        }
        for (run, chars, day) in std::mem::take(&mut *self.served.lock().expect("the served")) {
            self.inner.add_served(&run, chars, day);
        }
        self.inner.settle().await;
    }
}
