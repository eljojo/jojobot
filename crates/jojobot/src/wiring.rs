//! **The decorator assembly every `AppState` is built from.**
//!
//! Both the binary and the story harness need the same stack of decorators
//! wrapping the bare stores — the search index, and the mention resolvers
//! rule 260 depends on. Splitting that assembly by hand between two files is
//! how it drifted once already: the harness built its mailboxes and sessions
//! straight off the bare stores, with no mention decorator between them and
//! the index, for as long as the decorator has existed. Calling the same
//! functions is what makes that unrepresentable rather than merely
//! undesirable — there is exactly one place either caller could drop a
//! layer, and dropping it there breaks both at once.
//!
//! **Two stages, not one call, and here is why.** The binary has boot work
//! that has to land BETWEEN wrapping memory and wrapping mail and sessions:
//! a full index rebuild, and the one-time mention-text migration, which
//! reads `indexed.list_entities()` and has to run against the BARE mail and
//! session stores before either gets its own `Mentioning`. The story harness
//! needs neither — a fresh in-memory store has nothing to migrate and
//! rebuilds only on a restart. Splitting the assembly at that seam keeps the
//! seam explicit and keeps both stages equally shared: a caller can run its
//! own boot work between them, but cannot build `AppState`'s ports without
//! going through both, so neither stage's decorators can be dropped by one
//! caller and kept by the other.
//!
//! **The stack, from the store up:** the store told what the build supplies,
//! the fold, `Provisioned`, `Mentioning`, the index. The fold holds the stored
//! half and nothing below `Provisioned` knows what the build ships. Every caller
//! builds it through [`assemble_memory_with`], so no case proves a stack the
//! binary does not run.
//!
//! **What this does NOT unify.** Telling a store what the build supplies needs
//! `.knowing(supplied)`, a method each concrete store type implements on itself
//! rather than through `Memory` — `DoltMemory::knowing` and
//! `InMemoryMemory::knowing` are two different inherent methods with no
//! shared trait to call through generically, and unifying that would mean
//! adding it to the `Memory` trait for every adapter, a larger and separate
//! change. A caller does that step before calling [`open_provisioned`].
//! Everything from there on is composition over trait objects, which is what
//! this file shares.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use jojobot_adapters::deferred_counts::DeferredCounts;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::fold::mail::FoldedMailboxes;
use jojobot_adapters::fold::sessions::FoldedSessions;
use jojobot_adapters::fold::{Folded, SharedFold};
use jojobot_adapters::owners::MemoryOwners;
use jojobot_adapters::provisioned::Provisioned;
use jojobot_adapters::search::{IndexedMailboxes, IndexedMemory, IndexedSessions, Retrieval};
use jojobot_domain::clock::Clock;
use jojobot_domain::mailbox::mention as mailbox_mention;
use jojobot_domain::mailbox::{Mailboxes, OwnerIndex};
use jojobot_domain::memory::Memory;
use jojobot_domain::memory::mention;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::search::Search;
use jojobot_domain::session::Sessions;
use jojobot_domain::session::history::WriteStamp;
use jojobot_domain::session::mention as session_mention;
use jojobot_domain::teaching::Teachings;

/// **Run one startup step and log what it cost, on its own line.** Every step
/// that reads or rewrites the store goes through here, so no stretch of the boot
/// is silent: a step that takes a minute names itself with the time it took,
/// whatever it found to do. The line is logged whether the step succeeded or
/// not, because a step that failed after a minute is the one to read about.
async fn timed<T>(step: &'static str, work: impl std::future::Future<Output = T>) -> T {
    let started = std::time::Instant::now();
    let out = work.await;
    tracing::info!(
        step,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "boot step finished"
    );
    out
}

/// **Whether this process has already provisioned a store.** Set once, by
/// the first call to [`open_provisioned`] to reach it.
///
/// **Process-wide on purpose, and narrowly so.** The kind set
/// [`open_provisioned`] seeds is itself process-wide (see
/// `memory::kinds::load`'s own doc), so a second store provisioned in the
/// same process would already be reading and writing against the first
/// store's vocabulary with nothing anywhere saying so. This does not make the
/// kind set per-store, and it does not touch `kinds::seed`, `reload` or
/// `load` themselves — every caller that seeds a store directly, including
/// the real-store contract suite, is unaffected. It only refuses a second
/// call to THIS function in one process.
static PROVISIONED: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// **Stage zero: seed the kinds this build ships, then name the stored rows
/// under a supplied handle.** The store comes back as it went in: the layer that
/// supplies what the build ships is laid over the fold by [`assemble_memory_with`],
/// and nothing below it knows what the build ships.
///
/// **The order is enforced here rather than left to the caller.**
/// `stored_rows_under_supplied_handles` reads every stored entity, and reading
/// one means parsing its handle's kind — which a process that has not yet
/// loaded the kind set cannot do (`kinds::resolve` answers `SetNeverLoaded`).
/// So the kinds are seeded first, against the bare store, before anything reads
/// a row. Getting this backwards once took the whole server down at boot: the
/// check's `list_entities` hit the first stored row before any kind was
/// loaded, and every read since the process began refused with "the kind set
/// was never loaded".
///
/// `bare` must already carry `.knowing(supplied)` — see the module doc for
/// why that step stays with the caller.
///
/// **Refuses a second call in the same process** (see [`PROVISIONED`]),
/// before touching the store it was handed. A process serves one store.
pub async fn open_provisioned<M: Memory + Clone + 'static>(
    bare: M,
    supplied: Provisions,
) -> anyhow::Result<Arc<dyn Memory>> {
    if PROVISIONED.set(()).is_err() {
        anyhow::bail!(
            "a store is already provisioned in this process — a process serves one store, and \
             the kind set the first one seeded is process-wide (see memory::kinds::load); this \
             call was refused before touching the store it was handed"
        );
    }
    match timed("load-kinds", jojobot_domain::memory::kinds::seed(&bare)).await {
        Ok(kinds) => tracing::info!(kinds, "loaded the kinds this instance holds"),
        Err(e) => tracing::error!(
            error = %e,
            "KINDS NOT LOADED — the store could not be reached at startup, so no handle can be \
             read. A write or a read that has to resolve one — a subject, a mention written into \
             free text, a reference-typed field — is refused rather than guessed at; a write that \
             names no handle at all is not stopped by this alone. A restart once the store is \
             reachable puts it right."
        ),
    }
    // **A stored row at a handle the build now supplies does not stop the boot**
    // (rule 508). The stored row answers there, as `Provisioned` already
    // answers it in every read, and what the build ships stays under the keys
    // the row holds. Each such handle is named once, so the operator can see
    // which of their things a later build has come to share a name with.
    //
    // **Read against the bare store, before `Provisioned` is laid over it**:
    // the wrapped store would resolve the handle to the supplied record and
    // report nothing.
    match jojobot_domain::memory::owned::stored_rows_under_supplied_handles(&bare, &supplied).await
    {
        Ok(handles) => {
            for handle in handles {
                tracing::info!(
                    %handle,
                    "store: a stored row is already at a handle this build supplies; the stored \
                     row answers there"
                );
            }
        }
        Err(e) => tracing::warn!(
            error = %e,
            "STORED ROWS UNDER SUPPLIED HANDLES NOT CHECKED — the store could not be read. Every \
             read still answers a stored row before a supplied record, so nothing is served \
             wrongly; a restart once the store is reachable names them."
        ),
    }
    Ok(Arc::new(bare))
}

/// **Stage one: open the fold over the store, the layer that supplies what the
/// build ships over the fold, and the index over both.**
///
/// The stack, from the store up: the store carrying `.knowing(supplied)`, the
/// fold, `Provisioned`, `Mentioning`, the index. The fold answers the stored half
/// at every handle from the claims State and knows nothing of what the build
/// ships; `Provisioned` lays the shipped half on top and is the one place
/// shipped-ness lives. Both concrete wrappers come back, not trait objects, because a
/// caller runs its own boot work against each of them (the fold's own
/// `rebuild`, the index's full rebuild, or reading `list_entities` for the
/// mention-text migration) before stage two.
///
/// **The fold sits closest to the store, under `Mentioning` and the
/// index.** Both of those forward `fields` straight through (decision log
/// 292's mechanism is this one wrapper, not a copy in each), so wherever a
/// caller holds the outermost `Memory` — the index — a `fields` read
/// reaches the fold before it reaches the store.
pub async fn assemble_memory(
    resolved: Arc<dyn Memory>,
    supplied: Provisions,
) -> anyhow::Result<(Arc<Folded>, Arc<IndexedMemory>)> {
    assemble_memory_with(resolved, supplied, Clock::default()).await
}

/// **[`assemble_memory`], dating the claims the supply layer writes with `clock`**
/// (the clock the store beneath stamps with, so an instance acting out a day dates
/// an operator's name on a supplied record with that day).
pub async fn assemble_memory_with(
    resolved: Arc<dyn Memory>,
    supplied: Provisions,
    clock: Clock,
) -> anyhow::Result<(Arc<Folded>, Arc<IndexedMemory>)> {
    let folded = Arc::new(Folded::new(resolved));
    // **What the build supplies is laid over the fold**, the one place
    // shipped-ness lives. It sits UNDER the index on purpose: the index is a
    // reader, and a reader that saw something no other reader sees would be a
    // second seam.
    let provisioned: Arc<dyn Memory> =
        Arc::new(Provisioned::new(SharedFold(folded.clone()), supplied).on_clock(clock));
    // **Mentions resolve above the supply layer and below the index.** A mention
    // in a claim has to see the full entity list, and what search holds must
    // be what a reader sees.
    let memory: Arc<dyn Memory> = Arc::new(mention::Mentioning::new(provisioned));
    let indexed = Arc::new(
        IndexedMemory::with_writer(memory, folded.writer()).context("opening the search index")?,
    );
    Ok((folded, indexed))
}

/// The three ports left, wrapped in the decorators every jojobot serves
/// through, once memory is already open.
pub struct Wired {
    /// Mention-resolving — what `AppState.mailboxes` is.
    pub mailboxes: Arc<dyn Mailboxes>,
    /// The mail half of the search index, which reads the changes the writer
    /// publishes. Concrete, so a caller can call its own `rebuild` on it.
    pub mail_index: Arc<IndexedMailboxes>,
    /// Mention-resolving — what `AppState.sessions` is directly. Never
    /// further indexed: see `sessions_indexed`.
    pub sessions: Arc<dyn Sessions>,
    /// The same port as `sessions`, concrete: a call's counts are queued and not
    /// awaited, and a caller that stops the store settles them first.
    pub counts: Arc<DeferredCounts>,
    /// The same sessions, indexed — concrete, for a caller's own `rebuild`.
    /// `AppState.sessions` is `sessions` above, not this: a bot's own runs
    /// are indexed for `search` alone, the same asymmetry `main.rs` always
    /// had.
    pub sessions_indexed: Arc<IndexedSessions>,
    /// The one port over all three halves, refreshed from its own store on
    /// every answer.
    pub search: Arc<dyn Search>,
    /// The image of the board that `mailboxes` reads from, under the change
    /// count. A caller fills it with `rebuild` before anything reads.
    pub mail_image: Arc<FoldedMailboxes>,
    /// The image of the runs that `sessions` reads from, under the change
    /// count. A caller fills it with `rebuild` before anything reads.
    pub sessions_image: Arc<FoldedSessions>,
}

/// **Stage two: wrap mail and sessions, and open `search` over all three.**
///
/// `bare_mail` and `bare_sessions` are otherwise unwrapped — no index, no
/// mention resolution — the shape a caller's own boot-time migration, if it
/// runs one, needs them in.
pub fn assemble_ports(
    indexed: Arc<IndexedMemory>,
    bare_mail: Arc<dyn Mailboxes>,
    bare_sessions: Arc<dyn Sessions>,
    stamp: WriteStamp,
    clock: Clock,
) -> Wired {
    let writer = indexed.writer();
    // **Mentions resolve above the raw store and below the index here too**
    // — the same placement as memory's own `Mentioning`.
    //
    // **Both images count their writes**, so search can tell that nothing
    // changed without asking the store: every write to mail and to a run goes
    // through these ports.
    //
    // **And both are held in memory underneath that, closest to the store**
    // (decision log 292): the image answers every read once its `rebuild` has
    // run, and each image counts every write it takes on its way to the store.
    let mail_image = Arc::new(FoldedMailboxes::new(bare_mail).with_writer(writer.clone()));
    // **The run image and the store beneath it share one stamp**, so the records
    // of a change are one record rather than two with different times.
    let sessions_image =
        Arc::new(FoldedSessions::new(bare_sessions, stamp, clock).with_writer(writer));
    let bare_mail: Arc<dyn Mailboxes> = mail_image.clone();
    let bare_sessions: Arc<dyn Sessions> = sessions_image.clone();
    let mail_mentioned: Arc<dyn Mailboxes> = Arc::new(mailbox_mention::Mentioning::new(
        bare_mail,
        indexed.memory(),
    ));
    let sessions_mentioned: Arc<dyn Sessions> = Arc::new(session_mention::Mentioning::new(
        bare_sessions,
        indexed.memory(),
    ));

    // Mail goes through the search index too: the index reads each message the
    // writer publishes as changed, and boot loads the board once (the caller's
    // job — see each call site's own rebuild).
    let mail_index = Arc::new(IndexedMailboxes::new(
        mail_mentioned.clone(),
        indexed.index(),
    ));
    mail_index.subscribe();
    // **A bot's own runs, indexed for search alone.** `sessions` above stays
    // the mention-resolving port directly, and this wrapped copy is only a
    // source `Retrieval` reads from — and a caller's own `rebuild` target.
    let sessions_indexed = Arc::new(IndexedSessions::new(
        sessions_mentioned.clone(),
        indexed.index(),
    ));

    // **The retrieval port over all three halves.** Each refreshes itself
    // from its own store before search answers, so a record removed outside
    // jojobot stops being served.
    let search: Arc<dyn Search> = Arc::new(Retrieval::new(
        indexed.index(),
        vec![indexed, mail_index.clone(), sessions_indexed.clone()],
    ));

    // **The last wrap on the runs, so the web pages and the verbs hold one port.**
    // Counting a call is queued and the call is answered; see [`DeferredCounts`].
    let counts = Arc::new(DeferredCounts::new(sessions_mentioned));

    Wired {
        mailboxes: mail_mentioned,
        mail_index,
        sessions: counts.clone(),
        counts,
        sessions_indexed,
        search,
        mail_image,
        sessions_image,
    }
}

/// Where the SQL store keeps its data — **the service manager's answer, not
/// this binary's**. With a dynamic user the real path is systemd's to choose
/// and `STATE_DIRECTORY` is the stable name it hands over; the store sits in
/// `db` beneath it, so one directory holds everything jojobot owns.
pub fn resolve_store_dir() -> anyhow::Result<PathBuf> {
    std::env::var("STATE_DIRECTORY")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| PathBuf::from(s).join("db"))
        .context(
            "STORE MISSING — no state directory, so there is no store to serve mail and sessions \
             from. Set STATE_DIRECTORY (the service manager does).",
        )
}

/// The loopback port the store serves on. Fixed by default so an operator
/// debugging a live host knows where to look, and overridable because a
/// developer may already have something on it.
pub fn resolve_store_port() -> u16 {
    std::env::var("JOJOBOT_STORE_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3307)
}

/// Everything `AppState` needs once the store is open and every boot step
/// has run against it — the store handle included, because the connection
/// pool everything above holds is only good for as long as the process that
/// spawned the server is still running one. Dropping this drops the server
/// with it (`Dolt` kills its child on drop), so a caller holds it for the
/// life of whatever serves through the ports beside it.
pub struct Booted {
    /// **The store the server serves**, a clone that shares its journal flag with the
    /// store under `memory`. The binary hands it to [`require_journaled`] before it
    /// builds the app.
    pub served: DoltMemory,
    /// The store process and its pool. Kept alive rather than read from
    /// again — everything else here already holds the pool it needs.
    pub store: Dolt,
    /// What `AppState.memory` is.
    pub memory: Arc<dyn Memory>,
    /// What `AppState.search` is.
    pub search: Arc<dyn Search>,
    /// What `AppState.mailboxes` is.
    pub mailboxes: Arc<dyn Mailboxes>,
    /// The pushes waiting to go out, read from the same rows the mail store
    /// writes them into.
    pub outbox: Arc<dyn jojobot_domain::push::Outbox>,
    /// What `AppState.sessions` is.
    pub sessions: Arc<dyn Sessions>,
    /// The same port, concrete, to settle the queued counts before the store stops.
    pub counts: Arc<DeferredCounts>,
    /// What `AppState.teachings` is.
    pub teachings: Arc<dyn Teachings>,
    /// What `AppState.registry` is.
    pub registry: Arc<jojobot_mcp::sid::SessionRegistry>,
    /// What `AppState.requests` is: the ledger of request ids, in the same store
    /// the writes are stored in.
    pub requests: Arc<dyn jojobot_domain::request::Requests>,
    /// **The clock this server stamps with**, which is what `AppState.clock` is.
    /// The clock the boot was given, continued after the newest stamp the store
    /// already holds when that clock states a day.
    pub clock: Clock,
    /// **The one writer**, which subscribers read the State's changes from.
    pub writer: jojobot_adapters::writer::Writer,
    /// **The snapshots of the event log**: the caller runs their loop while it
    /// serves and ends it before the store stops, which takes the last snapshot.
    pub snapshots: Arc<jojobot_adapters::snapshot_keeper::ServingSnapshots>,
}

/// **The fill a server makes before it serves**: the fold takes a full read of
/// the store, then the search index takes a full scan. The binary's boot and the
/// story harness both call this, so a story serves from the image the operator's
/// server serves from. A failed read is not fatal: the store is the truth, and
/// refusing to start because a projection could not be built is worse than a thin
/// `search`. It says so loudly instead.
pub async fn fill_memory(folded: &Folded, indexed: &IndexedMemory) {
    fill_fold(folded).await;
    fill_search(indexed).await;
}

/// **The fold's fill**: the read of the kinds the store declares.
async fn fill_fold(folded: &Folded) {
    let filling = std::time::Instant::now();
    // **The renewals the heartbeat home holds are laid over the State first**: a renewal is
    // no event, and a fill reads nothing from the store.
    if let Err(e) = folded.load_leases().await {
        tracing::warn!(
            error = %e,
            "the heartbeat home could not be read, so every memory read goes to the store \
             until a write through this process fills the fold again"
        );
    }
    match folded.rebuild().await {
        Ok(things) => tracing::info!(
            things,
            elapsed_ms = filling.elapsed().as_millis() as u64,
            "fold: the claims State answers every memory read"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            "FOLD EMPTY — the boot read failed, so every memory read goes to the store until a \
             write through this process fills it again. Nothing is wrong; every read stays \
             correct and only slower until then."
        ),
    }
}

/// **The search index's fill**: a full scan of the memory the fold serves. It reads
/// the claims State, so it runs once the ledgers are open and, on a store whose import
/// is owed, once the import has run: before that the State holds no claims and every
/// document is read from the store one thing at a time.
async fn fill_search(indexed: &IndexedMemory) {
    match timed("search-memory", indexed.rebuild_scanned()).await {
        Ok(scan) => {
            tracing::info!(docs = scan.len(), "search: index built from a full scan");
            report_stored_records_over_the_ceiling(&scan);
        }
        Err(e) => tracing::warn!(
            error = %e,
            "SEARCH INDEX EMPTY — the boot scan failed, so `search` sees only what this process \
             writes from here on. The memory verbs are unaffected; restart once the store is \
             reachable to get a full index."
        ),
    }
}

/// **The mail search index's fill**: one full read of the board. A mention in a message
/// is rendered from the claims State, so it runs once the ledgers are open and, on a
/// store whose import is owed, once the import has run: before that the State cannot
/// answer and the read fails.
///
/// A failed board read is not fatal, exactly as a failed doc scan is not: the store is
/// the truth, the memory half is untouched, and `search` reports the gap in every
/// answer rather than passing it off as "nothing matched". Refusing to start over a
/// projection is worse than a thin one that admits what it is.
async fn fill_mail_search(mail_index: &IndexedMailboxes) {
    match timed("search-mail", mail_index.rebuild()).await {
        Ok(messages) => tracing::info!(messages, "search: mail indexed from a full board read"),
        Err(e) => tracing::warn!(
            error = %e,
            "MAIL SEARCH DEGRADED — the boot board read failed, so `search` starts with no \
             messages at all and says so (mail.searched: false). It does NOT stay that way: any \
             message this process posts or delivers is indexed as it goes, and from the first \
             one `search` reports partial coverage — real hits, with anything older than this \
             process missing. The mailbox verbs are unaffected; restart once the board reads to \
             get the whole store back."
        ),
    }
}

/// **The session search index's fill**: a bot's own runs, owner-scoped when a query asks,
/// so every bot's runs are indexed and each caller is served only its own. It runs
/// where the mail fill runs, for the same reason.
async fn fill_session_search(sessions_indexed: &IndexedSessions) {
    match timed("search-sessions", sessions_indexed.rebuild()).await {
        Ok(count) => tracing::info!(
            sessions = count,
            "search: sessions indexed from a full read"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            "SESSION SEARCH DEGRADED — the boot read of the runs failed, so `search` starts with \
             no session hits. Any run this process refreshes is indexed as it goes; restart once \
             the store reads to get the rest back."
        ),
    }
}

/// **Name the records the store already holds over the ceiling**, from the scan
/// the boot just indexed: no second read of the store. The write refusal keeps a
/// new record from exceeding one answer and nothing else finds the ones that
/// were written before it, so this is where a person learns they are there.
///
/// One warning per record, naming the thing, the record's address, its size and
/// the overage; one warning per thing whose own name, aliases and keys do not
/// fit, since no record on it can. When there are none, one line with the number
/// of records measured, so that silence is never read as a pass that did not run.
/// The measure is the write refusal's own.
fn report_stored_records_over_the_ceiling(scan: &[jojobot_domain::memory::search::DocScan]) {
    let found = jojobot_mcp::memory::claim_room::stored_records_over_the_ceiling(
        scan,
        jiff::Timestamp::now(),
    );
    for record in &found.over {
        tracing::warn!(
            thing = %record.thing,
            address = %record.address,
            size = record.size,
            over = record.size - record.room,
            "STORED RECORD OVER THE CEILING — a read of this thing cannot serve this record \
             whole in one answer. It was written before the write refusal existed. Nothing is \
             lost; a person decides whether it is shortened or kept as a page behind a pointer."
        );
    }
    for (thing, size, room) in &found.things_over {
        tracing::warn!(
            thing = %thing,
            size,
            over = size - room,
            "STORED THING OVER THE CEILING — its own name, aliases and keys do not fit one \
             answer, so no record on it can be served. Nothing is lost; a person shortens them."
        );
    }
    if found.over.is_empty() && found.things_over.is_empty() {
        tracing::info!(
            records = found.measured,
            "stored records: none is over the ceiling"
        );
    }
}

/// **Bring the store up, migrate it, and assemble everything `AppState`
/// needs from it** — the sequence a restart runs before it can serve
/// anything, moved here so a test can run it against a real store rather
/// than only a human watching the binary boot.
///
/// **A failure to bring the store up refuses the boot.** Mail and sessions
/// are served from this store, so a server that came up without it would
/// have no board to read and no run to resume, and would report that
/// emptiness as the truth. Refusing is the same fact said where somebody can
/// act on it. A migration that failed is not recorded as applied, so a
/// restart resumes where it stopped rather than skipping it.
///
/// **Everything after the store answers is best-effort.** Each step below
/// says, at its own call site, why a failure there does not refuse the boot
/// — the store is the truth, and every one of these is a cache, an index or
/// a convenience over it. Refusing to start over one of them failing would
/// be a worse outcome than serving on what the store already has.
pub async fn boot_store(dir: &Path, port: u16, clock: Clock) -> anyhow::Result<Booted> {
    Box::pin(boot_store_pushing(dir, port, clock, false)).await
}

/// **[`boot_store`], with the mail store told whether a post to a person's box
/// writes a push.** An instance with no push service set up passes `false`, and
/// then writes no outbox row nobody would send.
pub async fn boot_store_pushing(
    dir: &Path,
    port: u16,
    clock: Clock,
    pushing: bool,
) -> anyhow::Result<Booted> {
    Box::pin(boot_store_observed(
        dir,
        port,
        clock,
        pushing,
        jojobot_adapters::observe::Observation::default(),
    ))
    .await
}

/// The production boot with observations below the store's in-memory images.
pub async fn boot_store_observed(
    dir: &Path,
    port: u16,
    clock: Clock,
    pushing: bool,
    observation: jojobot_adapters::observe::Observation,
) -> anyhow::Result<Booted> {
    // **The SQL store jojobot runs itself**, brought up and migrated before
    // anything else is wired.
    let (store, applied) = timed("store-up", Dolt::ready(dir, port))
        .await
        .with_context(|| {
            format!(
                "STORE UNAVAILABLE — the store at {} did not come up, or its schema did not apply",
                dir.display()
            )
        })?;
    if applied.is_empty() {
        tracing::info!(dir = %dir.display(), "store: up, schema already current");
    } else {
        tracing::info!(dir = %dir.display(), applied = ?applied, "store: up, schema moved");
    }

    // **A clock that states a day continues after the newest stamp the store
    // already holds, on that day or after it.** It counts from midnight in every
    // process, so a process started over a store another process filled would
    // stamp its first writes before that process's last. The clock is made once
    // here and every stamp below, in the memory store and above it, comes from
    // this one.
    //
    // **Fatal on a stated clock.** A store that cannot answer here would leave a
    // clock that stamps from the day's midnight, and a new record may then sort
    // before an older one with nothing to say so afterwards. Refusing is the same
    // fact said where somebody can act on it. The real clock reads nothing here.
    let clock = match clock.stated() {
        None => clock,
        Some(day) => {
            let newest = jojobot_adapters::dolt::newest_stamp_from(store.pool(), day)
                .await
                .with_context(|| {
                    format!(
                        "STATED CLOCK NOT CONTINUED — the newest stamp from the stated day {day} \
                         on could not be read, so the server would stamp from the day's midnight \
                         and a new record could sort before an older one. Nothing stored was \
                         changed; start again once the store is reachable."
                    )
                })?;
            clock.continuing_after(newest)
        }
    };

    // **Memory is served from the store**, over the same pool as mail and
    // sessions. There is no second store to reach and nothing to carry: the
    // records moved, and the documents they came from are a person's copy now.
    // **…and what this build supplies over it.** The decorator resolves the
    // build's own half into every read and keeps a caller from storing it back,
    // and nothing above it has a word for either. It sits UNDER the index on
    // purpose: the index is a reader, and a reader that saw something no other
    // reader sees would be a second seam.
    // **Every row carries a badge before anything reads one.** A row gains one
    // when it is next rewritten, so a store where nothing is edited would keep
    // rows written before the column for ever. This reaches the rest, after the
    // migrations and before the index is built over them.
    //
    // **Not fatal.** The badge is nothing a caller can ask for yet, so a store
    // that could not be reached here is a store the boot already reports on —
    // and refusing to start over a column nothing reads would be worse than
    // saying so.
    //
    // **Once the claims import is done, no boot pass writes a claims row by SQL.**
    // The log is the claims' truth from then on and the rows are its projection: a
    // pass that rewrites a row on a later boot leaves the two disagreeing, and
    // nothing reconciles them. The passes below that do (the badge, the adoption of a
    // handle, the stale pointers, the field links, the forwarded links and the stored
    // row repairs) therefore run only before the import, which takes in what they
    // wrote. **After it, one that is still owed is named at error level and not
    // run**, so a build that adds or renames one cannot pass the upgrade gate.
    // Answered once, here, for this and for the journal switch further down.
    let import_done = jojobot_adapters::claims_import::claims_import_done(
        &jojobot_adapters::writer::Writer::default(),
        store.pool(),
    )
    .await
    .map_err(|why| {
        let line = claims_import_failure(&why);
        tracing::error!("{line}");
        anyhow::anyhow!("{line}")
    })?;
    let badging = DoltMemory::open(store.pool().clone());
    if !import_done {
        match timed("badge-the-unbadged", badging.badge_the_unbadged()).await {
            Ok(0) => {}
            Ok(given) => tracing::info!(given, "store: gave a badge to rows written before it"),
            Err(e) => tracing::warn!(
                error = %e,
                "BADGES NOT FILLED — rows written before the badge column still carry none. \
                 Nothing was lost and nothing reads them yet; a restart once the store is \
                 reachable fills them."
            ),
        }
    }

    // **One set, read by both halves.** The layer above resolves what the
    // build supplies into an answer; the store below has to see the same set
    // when its guard decides whether a handle names anything, or a claim
    // pointing at a supplied record is refused as naming nothing.
    let supplied = jojobot_mcp::provisions();
    let linking = DoltMemory::open(store.pool().clone()).knowing(supplied.clone());
    let bare_memory = DoltMemory::open(store.pool().clone())
        .knowing(supplied.clone())
        .on_clock(clock);
    let resolved = open_provisioned(bare_memory.clone(), supplied.clone()).await?;

    // **A handle the build stopped supplying, or renamed, keeps the writes the
    // operator made while it was supplied** (rule 508). They are filed under the
    // handle's own text with no row, so a read finds nothing and calls the handle
    // unknown. This gives such a handle a row, so it reads back as any stored
    // thing. **After the kinds are loaded**, which `open_provisioned` does: the
    // kind of the row comes from the handle. **Over an instance told what the
    // build supplies**, so a handle still supplied is left alone. Every boot, and
    // cheap when there is nothing to do: a build can stop supplying a handle at
    // any release.
    // **Only a handle a build once supplied is adopted**, so this build records
    // what it supplies, and what earlier builds supplied before the record
    // existed, before the pass reads the record.
    if let Err(e) = timed(
        "record-supplied-handles",
        linking.record_supplied_handles(&jojobot_mcp::retired_handles()),
    )
    .await
    {
        tracing::error!(
            error = %e,
            "SUPPLIED HANDLES NOT RECORDED — a handle this build stops supplying later will not \
             be given a row, and what the operator wrote on it will not be reachable. A restart \
             once the store is reachable records them."
        );
    }
    if import_done {
        // **An owed one-time pass is named, not run.** The claims-row passes below
        // do not run after the import; a missing marker here is a pass a build
        // added, renamed or never finished, and a repair of it goes through the
        // served stack, where it carries an event.
        match linking.claims_row_passes_owed().await {
            Ok(owed) => {
                for pass in owed {
                    tracing::error!(
                        pass,
                        "CLAIMS-ROW PASS OWED AFTER THE IMPORT: {pass}. Not run: after the \
                         import a repair is a write through the served stack, where it carries \
                         an event."
                    );
                }
            }
            Err(e) => tracing::error!(
                error = %e,
                "CLAIMS-ROW PASSES OWED AFTER THE IMPORT COULD NOT BE READ — which one-time \
                 passes are still owed on this store is not known. Nothing was run."
            ),
        }
    } else {
        match timed(
            "adopt-handles-without-a-row",
            linking.adopt_handles_without_a_row(),
        )
        .await
        {
            Ok(report) => {
                for handle in &report.adopted {
                    tracing::info!(
                        %handle,
                        "store: gave a row to a handle whose writes outlived its record, so it reads \
                         back as a stored thing"
                    );
                }
                for key in &report.left {
                    tracing::warn!(
                        %key,
                        "WRITES FILED UNDER A HANDLE OF A KIND THIS BUILD DOES NOT DECLARE — they \
                         were not given a row and no read reaches them. A person has to say what \
                         they are."
                    );
                }
            }
            Err(e) => tracing::error!(
                error = %e,
                "HANDLES WITHOUT A ROW NOT ADOPTED — what the operator wrote on a handle the build \
                 no longer supplies is still in the store and not reachable. Nothing was lost; a \
                 restart once the store is reachable repeats the pass."
            ),
        }

        // **`fact.edge_object` (and its `fact_write` mirror), `fact_event_ref.entity`
        // and `entity.parent` onto the badge each names, for a row written before
        // this build resolved them at write time** (rule 268). Runs after the two
        // passes above for the same reason: it reads the badge and the rename
        // history they just made current. **And after the adoption above**: a
        // pointer at a handle the build stopped supplying names nothing until the
        // adoption gives that handle a row, so a scan that ran first would report
        // it as unresolvable at every upgrade. **Over the instance that is told what
        // the build supplies**, which `badging` is not: a pointer at a shipped record
        // has no row to resolve through, and is valid as it stands.
        //
        // **Louder than its two neighbours, on purpose.** Those two leave a row
        // merely unreachable until the next restart. This one, left unresolved,
        // leaves a stale handle sitting in a row a later handle collision could
        // still hijack — the exact defect this rule exists to make unrepresentable
        // — so an operator reading the log has to see it as a problem to repair,
        // not a routine retry. It is still not fatal to boot: refusing to serve a
        // live instance over historical rows would be a worse outcome than
        // reporting on itself loudly and continuing.
        match timed(
            "resolve-stale-pointer-columns",
            linking.resolve_stale_pointer_columns(),
        )
        .await
        {
            Ok(0) => {}
            Ok(rewritten) => tracing::info!(
                rewritten,
                "store: resolved stale pointer columns onto the badges they name"
            ),
            Err(e) => tracing::error!(
                error = %e,
                "POINTERS NOT RESOLVED — the values named above still hold a stale handle rather than \
                 a badge, and a person has to repair them. Nothing already resolved was undone; a \
                 restart repeats the scan and finds less to do."
            ),
        }

        // **The field-link step**, after kinds load. It marks
        // links and reconciles their rows. Unresolved and ambiguous handles stay
        // text and are reported, because the pass does not guess. A finished pass keeps
        // its text decisions; the link table is checked and rebuilt when it disagrees.
        // **Over an instance that is told what the build supplies**, which `badging`
        // is not: a value naming a shipped record has no row to resolve through, and
        // an instance with no provisions reads that handle as naming nothing and
        // leaves the value as text with no link.
        timed("field-links", field_links::boot_field_links(&linking)).await;

        // **Links a fold of an older build left on the forwarding row, repointed at
        // the thing it ended in.** Runs after the field-link pass, which makes the link
        // table agree with the writes it reads. Marked finished once it has
        // committed and skipped no forward, so it is made once; a forward it could
        // not place keeps it open and is warned about once, the first boot that meets it.
        match timed("migrate-forwarded-links", linking.migrate_forwarded_links()).await {
            Ok(report) if report.settled => {
                tracing::info!("store: links on forwarding rows: already done");
            }
            Ok(report) => tracing::info!(
                repointed = report.repointed,
                skipped = report.skipped.len(),
                "store: repointed the field links that named a folded thing onto the thing it \
             ended in"
            ),
            Err(e) => tracing::error!(
                error = %e,
                "FIELD LINKS ON FORWARDING ROWS NOT REPOINTED — a field that names a folded thing \
                 still names the row that forwards. Nothing was lost; a restart repeats the pass."
            ),
        }

        // **The one-off repairs of stored rows**, such as old merges.
        // A row a repair cannot place is named and left for the storage check.
        for (pass, outcome) in timed("repair-stored-rows", linking.repair_stored_rows()).await {
            match outcome {
                jojobot_adapters::dolt::Migrated::Ran(rows) => {
                    tracing::info!(pass, rows, "store: repair pass finished")
                }
                jojobot_adapters::dolt::Migrated::Settled => {
                    tracing::info!(pass, "store: repair pass already done")
                }
                jojobot_adapters::dolt::Migrated::Skipped(reason)
                | jojobot_adapters::dolt::Migrated::Failed(reason) => tracing::error!(
                    pass,
                    error = %reason,
                    "STORE REPAIR NOT FINISHED — nothing the pass already wrote was undone, and the \
                     storage check below still reports what it left. A restart repeats the pass."
                ),
            }
        }
    }

    // **The storage check: one read-only pass over the old rows for the damage a
    // cut-off write leaves, after every migration above and before the fold is
    // filled.** It repairs nothing. **It runs only on the boot that imports those rows
    // onto the log.** After the import every write puts its rows and its event in one
    // transaction, so the damage it names is data from before the import, and a scan
    // of every table at each boot finds nothing new. **A check that could not read the
    // store stops this boot before the import**: the import marks the rows done and no
    // later boot checks, so the next boot must be an importing boot again.
    if !import_done {
        timed(
            "storage-check",
            crate::storage_check::check_before_the_import(
                &jojobot_adapters::dolt::storage_check::DoltStorageCheck::open(
                    store.pool().clone(),
                ),
            ),
        )
        .await?;
    }

    // **Wrapped in the decorators the story harness shares too** — see this
    // module's own doc for why this is two stages rather than one. The search
    // projection sits in FRONT of the store, so every write through the port
    // keeps the index current. Boot is a plain full re-scan — and a failed
    // scan is not fatal: the store is the truth, and refusing to start
    // because a projection couldn't be built is worse than a thin `search`.
    // It says so loudly instead.
    let (folded, indexed) =
        assemble_memory_with(observation.memory(resolved), supplied.clone(), clock).await?;
    folded.writer().set_boot_migrations(&applied);
    // **The ledgers open before anything fills, when the import is done**: the State
    // answers nothing until they are open, and a fill that ran first would read the
    // store thing by thing for every document of the index. A store whose import is
    // still owed has no State to open; its fill reads the store, once.
    if import_done {
        Box::pin(timed(
            "open-ledgers",
            folded.writer().open_ledgers(store.pool()),
        ))
        .await
        .map_err(|why| {
            let line = format!("the ledgers could not be opened at startup: {why}");
            tracing::error!("{line}");
            anyhow::anyhow!("{line}")
        })?;
    }
    // **A store whose import is owed fills the index after the import**, below.
    if import_done {
        fill_memory(&folded, &indexed).await;
    } else {
        fill_fold(&folded).await;
    }
    // **A boot write is bare only before the import.** Once the import is done the
    // State exists, so the repair passes below write through a journaled store and
    // every row they write has an event. Before the import they write bare rows and
    // the import takes them in; a refresh then reads the store, because the log
    // holds no State yet.
    // `import_done` was answered before the first linking-store pass above.
    match import_done {
        true => bare_memory.start_journaling(),
        false => folded.before_the_import(true),
    }

    // **The ports mail and sessions are served from.** Rows in the SQL store,
    // both over the one pool.
    //
    // The owner index is the production one and it reads Memory: a box is
    // created FOR somebody, the entity world is somewhere else now, and "does
    // this handle resolve" is the whole of what crosses. It reads through the
    // projection so a bot created this session is an owner this session.
    let owners: Arc<dyn OwnerIndex> = Arc::new(MemoryOwners::new(indexed.memory()));
    let bare_mail_store = match pushing {
        true => DoltMailboxes::open(store.pool().clone(), owners)
            .pushing()
            .on_clock(clock),
        false => DoltMailboxes::open(store.pool().clone(), owners).on_clock(clock),
    };
    let bare_mail_store = Arc::new(bare_mail_store.with_writer(folded.writer()));
    let outbox: Arc<dyn jojobot_domain::push::Outbox> = bare_mail_store.clone();
    let session_stamp = WriteStamp::new();
    let bare_sessions = Arc::new(
        DoltSessions::open(store.pool().clone())
            .on_clock(clock)
            .stamped_by(session_stamp.clone())
            .with_writer(folded.writer()),
    );

    // **The one-time text migration (rule 260).** A journal beat or a
    // mailbox message written before mention resolution reached these ports
    // may still hold a bare `@kind:slug`; this rewrites it onto the badge,
    // once, against the bare stores — before either is wrapped in its own
    // `Mentioning` below. It is not a migration proper, for the same reason
    // `DoltMemory::badge_the_unbadged` is not one: it needs the
    // badged entity list, which exists only now that the memory store has
    // run its own boot steps. Idempotent by construction — see
    // `DoltSessions::migrate_mentions`'s own doc — so a failed half is not
    // lost progress. A pass that finished is marked in the store, and a later
    // boot reads none of its table (old text naming a handle nothing wore then
    // stays text; see `PASSES` in the adapter). A pass that failed or was
    // skipped is not marked, and the next boot runs it again.
    //
    // The decision of what a failed read means to each migration —
    // distinct from an empty store, which is what `Migrated::Skipped`
    // exists to say — lives in `migrate_permanent_ids` itself, where it can
    // be tested against a real store; this only renders what came back.
    for (name, outcome) in timed(
        "permanent-ids",
        jojobot_adapters::dolt::migrate_permanent_ids(
            store.pool(),
            &*indexed.memory(),
            &bare_mail_store,
            &bare_sessions,
        ),
    )
    .await
    {
        match outcome {
            jojobot_adapters::dolt::Migrated::Ran(n) => {
                tracing::info!(rewritten = n, migration = name, "permanent ids: migrated")
            }
            jojobot_adapters::dolt::Migrated::Settled => {
                tracing::info!(migration = name, "permanent ids: already done")
            }
            jojobot_adapters::dolt::Migrated::Skipped(reason) => tracing::warn!(
                error = %reason,
                migration = name,
                "PERMANENT-ID MIGRATION SKIPPED — the read it needed failed, so nothing was \
                 rewritten rather than guessing the store is empty. Not fatal; a restart \
                 retries."
            ),
            jojobot_adapters::dolt::Migrated::Failed(reason) => tracing::warn!(
                error = %reason,
                migration = name,
                "PERMANENT-ID MIGRATION FAILED — a restart retries, and nothing already \
                 migrated is undone."
            ),
        }
    }

    // **The one-time pass that gives a thing whose schedule cannot be read the
    // day it became late.** The owed read selects on the stored due day alone, so
    // a loop left unreadable before a write stored one for it never reached the
    // read. Stamped with the day of this boot in the instance's zone (UTC when it
    // holds none), once, and marked finished; a thing that becomes unreadable
    // afterwards is stamped by the write that made it so.
    // Not fatal: a pass that failed or was skipped is owed again at the next boot.
    match timed("due-days", async {
        jojobot_adapters::dolt::backfill_unreadable_due_days(
            store.pool(),
            &*indexed.memory(),
            the_day_of_this_boot(&*indexed.memory(), &clock).await,
        )
        .await
    })
    .await
    {
        jojobot_adapters::dolt::Migrated::Ran(n) => {
            tracing::info!(stamped = n, "due days: stamped what could not be read")
        }
        jojobot_adapters::dolt::Migrated::Settled => {
            tracing::info!("due days: already stamped")
        }
        jojobot_adapters::dolt::Migrated::Skipped(reason) => tracing::warn!(
            error = %reason,
            "UNREADABLE-DUE PASS SKIPPED — the read it needed failed, so nothing was stamped. \
             Not fatal; a restart retries."
        ),
        jojobot_adapters::dolt::Migrated::Failed(reason) => tracing::warn!(
            error = %reason,
            "UNREADABLE-DUE PASS FAILED — some things that cannot say when they fall due were \
             not stamped, so the owed read may miss them. A restart retries."
        ),
    }

    let requests_pool = store.pool().clone();
    // **Teaching is served from the event log.** The log's connection holds the
    // one-writer lock, so a second process cannot start beside this one. The old
    // rows seed the first boot's one-way import.
    let (logged_teachings, snapshots) =
        jojobot_adapters::teaching_log::serving_kept_after_migrations(
            store.pool(),
            folded.writer(),
            &applied,
        )
        .await
        .map_err(|e| anyhow::anyhow!("TEACHING LEDGER UNAVAILABLE — {e}"))?;
    tracing::info!("teaching ledger: open over the event log");
    let teachings: Arc<dyn Teachings> = observation.teachings(Arc::new(logged_teachings));

    // **Wrapped in the same decorators the story harness shares** — see this
    // module's own doc.
    let wired = assemble_ports(
        indexed.clone(),
        observation.mailboxes(bare_mail_store),
        observation.sessions(bare_sessions),
        session_stamp,
        clock,
    );
    let sessions = wired.sessions.clone();

    // **Mail, runs and the teaching ledger are held in memory too, before
    // anything reads them** (decision log 292). Each fill is a full read of its
    // own store, once; a failed fill is not fatal, because the store is the
    // truth and every read answers from it until a write fills the image again.
    let filling = std::time::Instant::now();
    match wired.sessions_image.rebuild().await {
        Ok(runs) => tracing::info!(
            runs,
            elapsed_ms = filling.elapsed().as_millis() as u64,
            "fold: every run is held in memory, from a full read"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            "RUNS NOT HELD IN MEMORY — the boot read failed, so every read of a run goes to the \
             store until a write through this process fills the image again. Nothing is wrong; \
             every read stays correct and only slower until then."
        ),
    }
    let filling = std::time::Instant::now();
    match wired.mail_image.rebuild().await {
        Ok(messages) => tracing::info!(
            messages,
            elapsed_ms = filling.elapsed().as_millis() as u64,
            "fold: every box and message is held in memory, from a full read"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            "MAIL NOT HELD IN MEMORY — the boot read failed, so every read of the board goes \
             to the store until a write through this process fills the image again. Nothing is \
             wrong; every read stays correct and only slower until then."
        ),
    }
    // Mail goes into the SAME index — one front door, one ranked list. The board is
    // read once at boot, below or after the import (see `fill_mail_search`).
    if import_done {
        fill_mail_search(&wired.mail_index).await;
    }
    let mailboxes: Arc<dyn Mailboxes> = wired.mailboxes;
    // **The retrieval port holds both halves, because an answer spans both.**
    // Each half refreshes itself from its own store before a search answers, so
    // a record removed outside jojobot — the only way one leaves at all — stops
    // being served. Neither decorator can reach the other's store, which is why
    // the port is not on either of them.
    // **The third half: a bot's own runs.** Owner-scoped when a query asks, so
    // every bot's runs are indexed and each caller is served only its own.
    if import_done {
        fill_session_search(&wired.sessions_indexed).await;
    }
    let search = wired.search;

    // **Today's claims, fields and identities enter the event log once**, after
    // the legacy row repairs and before entity-creating startup passes. Entity
    // creation is admitted over this State, so it cannot run before the import.
    // A log that already holds a claims event is never imported into twice.
    match timed(
        "claims-import",
        Box::pin(jojobot_adapters::claims_import::import_claims_once(
            &folded.writer(),
            store.pool(),
            &supplied,
            clock.now(),
        )),
    )
    .await
    {
        Ok(jojobot_adapters::claims_import::Imported::Done {
            events,
            empty_merge_numbers,
            skipped_homes,
            dangling_pointers,
            skipped_key_writes,
        }) => {
            tracing::info!(events, "imported today's claims into the event log");
            // **Covered before anything serves**, so a stop with no orderly end does
            // not leave the next boot to replay the import. The teaching import's
            // snapshot is of a log that held no claims yet.
            snapshots.after_import().await;
            // **Named once, at info**: the numbers stay empty and are never
            // reissued, and they do not stop the boot.
            // **Each home the import skipped, with its claim count**: its rows were
            // removed by hand, they stay in the old tables, and the storage check
            // keeps naming them.
            for (home, claims) in &skipped_homes {
                tracing::info!(
                    home = %home,
                    claims,
                    "the import skipped the claims of a handle nothing holds; they stay in the old tables"
                );
            }
            // **Each pointer that names nothing**, imported as written: the deployed
            // boot logged such a value and served, and so does this one. Info, like
            // the skipped homes: the upgrade gate fails a boot on any warning, and
            // this is a state the import tolerates, not a fault.
            for pointer in &dangling_pointers {
                tracing::info!(
                    table = pointer.table,
                    row = %pointer.row,
                    column = %pointer.column,
                    value = %pointer.value,
                    "the import kept a pointer that names nothing the store holds, as written"
                );
            }
            // **Key writes whose claim no row holds**, skipped: the old tables keep
            // them, and the deployed build served such a store, so the boot goes on.
            // Info, like the homes: a state the import tolerates, not a fault.
            name_skipped_key_writes(&skipped_key_writes);
            if !empty_merge_numbers.is_empty() {
                tracing::info!(
                    numbers = ?empty_merge_numbers,
                    "the store holds no merge under these numbers; they stay empty and are not reissued"
                );
            }
        }
        Ok(jojobot_adapters::claims_import::Imported::AlreadyDone) => {
            tracing::info!("claims import: already done")
        }
        // **A failed import stops the boot, whatever the error** (the import runs
        // once and completes before the server answers and before any writer
        // emits). A store that failed transiently heals on the restart, because
        // nothing was appended and the import runs again; a data failure needs a
        // fix and is loud. A boot that went on would serve a state with no history.
        Err(why) => {
            let line = claims_import_failure(&why);
            tracing::error!("{line}");
            anyhow::bail!("{line}");
        }
    }

    // **The renewals the heartbeat home holds go over the State the import filled**: a
    // boot whose import was owed filled the fold before the State held any claim.
    if !import_done && let Err(e) = folded.load_leases().await {
        tracing::warn!(
            error = %e,
            "the heartbeat home could not be read, so every memory read goes to the store \
             until a write through this process fills the fold again"
        );
    }

    // **Startup writes use the imported State and emit their own events.** The
    // legacy repair rows are imported; entity seeds and role migration now write
    // through the journal, before the supply reconcile and final search fill.
    if !import_done {
        folded.before_the_import(false);
        bare_memory.start_journaling();
    }

    let registry = timed(
        "startup-passes",
        run_startup_passes(&sessions, &indexed.memory(), &mailboxes, &clock),
    )
    .await;
    let seed_memory: Arc<dyn Memory> = indexed.memory();
    // **A role claimed before roles were objects is carried onto its object.** An
    // older build kept the holder and the moment on the bot, and nothing reads
    // them as a lease now, so a store restored from before the change would seat a
    // second session in every such role. Each claim is written onto its role
    // object, the keys come off the bot, and the pass is marked finished. Not
    // fatal: a pass that failed or was skipped is owed again at the next boot, and
    // the keys of a role that could not be moved stay where they are.
    match timed("old-role-claims", async {
        jojobot_domain::log::claims::job::within(
            jojobot_mcp::memory::engine_capture_job(&clock),
            jojobot_adapters::dolt::move_old_role_claims_once(
                store.pool(),
                seed_memory.as_ref(),
                the_day_of_this_boot(seed_memory.as_ref(), &clock).await,
            ),
        )
        .await
    })
    .await
    {
        jojobot_adapters::dolt::Migrated::Ran(moved) => {
            tracing::info!(moved, "carried the old role claims onto their role objects")
        }
        jojobot_adapters::dolt::Migrated::Settled => {
            tracing::info!("old role claims: already carried")
        }
        jojobot_adapters::dolt::Migrated::Skipped(reason) => tracing::warn!(
            error = %reason,
            "OLD ROLE CLAIMS NOT CARRIED — the bots could not be read at startup. Nothing was \
             written; a role claimed in the old shape reads as empty until a restart repeats \
             the pass."
        ),
        jojobot_adapters::dolt::Migrated::Failed(reason) => tracing::warn!(
            error = %reason,
            "OLD ROLE CLAIMS NOT ALL CARRIED — a role named above was not moved, so it reads as \
             empty until a restart repeats the pass."
        ),
    }

    // **A later boot binds the records a new build supplies**, after the startup
    // seeds: the difference between the supply list and the log, in one batch, and
    // nothing when the list is unchanged. A failure stops the boot, as the import's.
    //
    // **The store side of the shipped declarations is read from the bare store, never
    // through the served stack**: the fold answers declared types from the State, so a
    // reconcile fed by it would compare the State with itself and append nothing. Until
    // declarations are events, the store is their authority and this reconcile is the
    // one bridge to the log.
    match timed(
        "claims-reconcile",
        Box::pin(reconcile_claims_supply(
            &folded.writer(),
            &store,
            &supplied,
            &bare_memory,
            &clock,
        )),
    )
    .await
    {
        Ok(0) => tracing::info!("claims reconcile: the log holds the supply list"),
        Ok(events) => tracing::info!(events, "bound the records this build newly supplies"),
        Err(why) => {
            let line = supply_reconcile_failure(&why);
            tracing::error!("{line}");
            anyhow::bail!("{line}");
        }
    }

    // **The search index fills from the State now that the import has run.** The
    // import opened the ledgers and the State holds every claim. Mail and the runs fill
    // beside it, because a mention in either is rendered from that State.
    if !import_done {
        fill_search(&indexed).await;
        fill_mail_search(&wired.mail_index).await;
        fill_session_search(&wired.sessions_indexed).await;
    }

    Ok(Booted {
        served: bare_memory,
        store,
        memory: indexed.memory(),
        search,
        mailboxes,
        outbox,
        sessions,
        counts: wired.counts.clone(),
        teachings,
        registry,
        requests: observation.requests(Arc::new(
            jojobot_adapters::dolt::requests::DoltRequests::new(requests_pool)
                .on_clock(clock)
                .with_writer(folded.writer()),
        )),
        clock,
        writer: folded.writer(),
        snapshots,
    })
}

/// **The door of the server: a store that does not take part in the event log is
/// refused.** A bare store writes rows and emits no event, so every write served
/// would leave the log short without a word. The binary calls this with the store
/// that arrives from the boot, before it builds the app.
pub fn require_journaled(store: &DoltMemory) -> anyhow::Result<()> {
    anyhow::ensure!(
        store.is_journaled(),
        "the store about to be served is not journaled, so its writes would leave no event"
    );
    Ok(())
}

/// **The passes that run after the stores are wired and before anything
/// serves**: the handle registry is filled from the board, the default identity,
/// the instance record and the shipped types are seeded. The binary's boot and
/// the story harness both call this, so breaking a pass here reddens a story. A
/// pass that cannot read its store logs what it cost and does not stop the boot.
///
/// What stays out is what needs the real store: the old role claims, which want
/// the pool, and the kinds, which the store opens with.
pub async fn run_startup_passes(
    sessions: &Arc<dyn Sessions>,
    memory: &Arc<dyn Memory>,
    mailboxes: &Arc<dyn Mailboxes>,
    clock: &Clock,
) -> Arc<jojobot_mcp::sid::SessionRegistry> {
    let seed_memory = memory.clone();
    // **The handle registry, filled from the board before anything is served.**
    // Eagerly rather than on first miss: a lazy rebuild would hand the first
    // caller after a restart a different answer from the second, and that is the
    // class of difference nobody can reproduce.
    //
    // A failed read is not fatal, for the same reason a failed index scan is
    // not. What it costs is stated rather than hidden: handles minted before the
    // restart come back "that session is gone", the work on the board is
    // untouched, and booting again offers it back by what it was working on.
    let registry = Arc::new(jojobot_mcp::sid::SessionRegistry::new());
    match sessions.all_sessions().await {
        Ok(board) => {
            let rebuilt = registry.rebuild_from(&board);
            tracing::info!(
                recovered = rebuilt.recovered,
                cards = board.len(),
                "sessions: handle registry rebuilt from the board"
            );
            // **The notes a card has spent, and the notes past their keep
            // window, go first.** What is read next is then only the notes of
            // runs that have not written and are still inside the window, so a
            // key past its window opens nothing at the first start that finds it.
            if let Err(e) = sessions
                .prune_minted(clock.now() - jojobot_domain::session::MINTED_NOTE_KEPT)
                .await
            {
                tracing::warn!(error = %e, "spent notes of minted runs could not be pruned");
            }
            // **The runs a boot handed a key and that have not written yet**
            // have no card, so only their note can bring them back.
            match sessions.minted_without_a_card().await {
                Ok(minted) => {
                    let put_back = registry.rebuild_minted(&minted);
                    tracing::info!(
                        put_back,
                        "sessions: keys of runs that had not written put back"
                    );
                }
                Err(e) => tracing::warn!(
                    error = %e,
                    "RUN KEYS NOT RECOVERED — the notes of runs that had not written could \
                     not be read at startup, so those runs' keys answer 'opens no session'. \
                     Booting again begins a run; nothing on the board was lost."
                ),
            }
            // **Only when there is something to say.** A clean rebuild — every
            // gap between `cards` and `recovered` explained by a card with no
            // `sid` at all — reports nothing further: the routine gap already
            // has its own count, and a line that fired on every boot would
            // stop meaning anything the day it fired on one that mattered.
            if rebuilt.unreadable > 0 {
                tracing::warn!(
                    unreadable = rebuilt.unreadable,
                    "SESSION HANDLE UNREADABLE — a stored sid failed the shape check and was \
                     not put back into the registry. Nothing this process writes produces one, \
                     so this names damage on the board rather than the ordinary pre-handle gap. \
                     The session itself is untouched; only its handle is gone, and booting its \
                     bot again offers the run back by what it was working on."
                );
            }
        }
        Err(e) => tracing::warn!(
            error = %e,
            "SESSION HANDLES NOT RECOVERED — the board could not be read at startup, so every \
             handle issued before this restart now answers 'that session is gone'. Nothing on the \
             board was lost: booting an identity still offers its runs back by what they were \
             working on. Restart once the store is reachable to recover the handles."
        ),
    }

    // **There is never a jojobot with no bot.** The default identity arrives
    // with the software, before anything serves — which is what makes the
    // write gate shippable at all: an identity IS a bot, so a server with none
    // could never create the first one through its own surface.
    for (bot, seeded) in
        jojobot_mcp::seed::ensure_shipped_identities(&seed_memory, mailboxes, clock).await
    {
        match seeded {
            jojobot_mcp::seed::Seeded::Created => {
                tracing::info!(bot, "seeded a shipped identity")
            }
            jojobot_mcp::seed::Seeded::BoxOpened => {
                tracing::info!(bot, "opened the missing box of a shipped identity")
            }
            jojobot_mcp::seed::Seeded::AlreadyThere => {}
            jojobot_mcp::seed::Seeded::Unreachable(why) => tracing::warn!(
                bot,
                error = %why,
                "SHIPPED IDENTITY NOT SEEDED — the error says why, so this instance may have no such \
                 bot or no box for it. Nothing was lost. A restart puts it right only when the \
                 store was unreachable; an exact handle collision needs a person to rename or \
                 merge the thing that holds the handle."
            ),
        }
    }

    // **The instance's own record, there from the first boot.** The operator,
    // the zone and every setting the instance holds are keys on it, so a first
    // write onto it must not need a step that only makes it. Created only when
    // no row exists: an instance that already holds one is left as it is.
    match jojobot_mcp::seed::ensure_instance_record(&seed_memory).await {
        jojobot_mcp::seed::Seeded::Created => {
            tracing::info!(
                record = jojobot_domain::memory::INSTANCE_RECORD,
                "seeded the instance record"
            )
        }
        jojobot_mcp::seed::Seeded::AlreadyThere | jojobot_mcp::seed::Seeded::BoxOpened => {}
        jojobot_mcp::seed::Seeded::Unreachable(why) => tracing::warn!(
            error = %why,
            "INSTANCE RECORD NOT SEEDED — nothing was written and nothing was lost; the operator \
             and the zone cannot be written until the record exists. A restart once the store is \
             reachable puts it right."
        ),
    }

    // **The vocabulary the software ships, declared on every boot.** Written
    // unconditionally: a shipped name is closed to callers, so the only
    // declaration this replaces is a previous build's, and that is how a key
    // this build added reaches an instance that is already running.
    match jojobot_mcp::seed::ensure_shipped_types(&seed_memory).await {
        Ok(types) => tracing::info!(types, "declared the types this build ships"),
        Err(e) => tracing::warn!(
            error = %e,
            "SHIPPED TYPES NOT DECLARED — the store could not be reached at startup, so a caller \
             asking for one of them is told the name is not declared. Nothing was written and \
             nothing was lost; a restart once the store is reachable puts it right."
        ),
    }

    // **A rule a type holds is switched off in this release** (rules 634 and 636):
    // said once, so a store that holds some is not read as one that applies them.
    match jojobot_mcp::seed::types_holding_a_switched_off_rule(&seed_memory).await {
        Ok(held) if !held.is_empty() => tracing::warn!(
            types = ?held,
            "TYPE RULES SWITCHED OFF — these types hold a `must`, and this release refuses no \
             write by it. Nothing was lost; the rules stay stored."
        ),
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "the types could not be read for their rules"),
    }

    registry
}

/// **The day a boot-time pass stamps**, read the way a run that states no zone is
/// answered: in the instance's zone, and in UTC when the instance holds none.
async fn the_day_of_this_boot(memory: &dyn Memory, clock: &Clock) -> jiff::civil::Date {
    clock.today_in(&jojobot_mcp::orientation::instance_zone::unzoned_frame(memory).await)
}

pub mod field_links;

/// **The words of the boot line that names the key writes the import skipped**, a
/// write of a claim no row holds. The boot logs them and the upgrade gate reads
/// them, from this one constant, so the gate cannot watch words the boot no longer
/// says.
pub const SKIPPED_KEY_WRITES_LINE: &str = "skipped key writes whose claim no row holds";

/// **Name the key writes the import skipped**, a write of a claim no row holds: the
/// old tables keep them, and the deployed build served such a store, so the boot
/// goes on. One info line, like the homes the import skips: a state the import
/// tolerates, not a fault. Each write is named (thing, key and place), up to a
/// bound, so a reader of the log can find it in the old table. A write of a claim a
/// merge did not map is left out with the claim and is not among them. The words are
/// the constant the upgrade gate reads, and the boot calls this in its `Done` arm.
fn name_skipped_key_writes(skipped_key_writes: &[String]) {
    const NAMED: usize = 20;
    if skipped_key_writes.is_empty() {
        return;
    }
    let mut keys = skipped_key_writes
        .iter()
        .take(NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if skipped_key_writes.len() > NAMED {
        keys.push_str(&format!(", and {} more", skipped_key_writes.len() - NAMED));
    }
    tracing::info!(
        count = skipped_key_writes.len(),
        keys = %keys,
        "the import {SKIPPED_KEY_WRITES_LINE}; they stay in the old tables"
    );
}

/// **What the boot says when the claims import stops**, for the log and for the
/// error, so the two cannot differ. A failure to reach the store says the next
/// start tries again. A row the import will not take says that starting again
/// fails the same way, and names the one step: report the line, because the fix
/// is a build that imports the row. It never tells anyone to change production
/// rows (rule 796: a fault in production is fixed forward).
fn claims_import_failure(why: &jojobot_adapters::claims_import::ClaimsImportError) -> String {
    claims_failure("THE CLAIMS IMPORT", why)
}

/// **The same words for the boot's reconcile of the supply list**: it refuses a
/// batch the same way, and a refusal does not heal on a restart there either.
fn supply_reconcile_failure(why: &jojobot_adapters::claims_import::ClaimsImportError) -> String {
    claims_failure("THE SUPPLY LIST RECONCILE", why)
}

/// One function chooses the words of a boot pass of the claims import by whether
/// a restart can heal what failed, so no pass tells a refusal as a retry.
fn claims_failure(pass: &str, why: &jojobot_adapters::claims_import::ClaimsImportError) -> String {
    if why.heals_on_restart() {
        format!(
            "{pass} FAILED — nothing was appended to the log; the boot stops \
             and the next start tries again. {why}"
        )
    } else {
        // The fault is a row for most kinds and an event for the log; what fixes
        // it is a build that takes the row, or one that reads the event.
        let (found, fix) = match why {
            jojobot_adapters::claims_import::ClaimsImportError::Log(_) => {
                ("FOUND A LOG EVENT IT CANNOT READ", "a build that reads it")
            }
            _ => (
                "FOUND STORED DATA IT WILL NOT TAKE",
                "a build that imports this row",
            ),
        };
        format!(
            "{pass} {found} — nothing was appended to the log and the boot stops. Starting \
             again fails the same way. Report this line: the fix is {fix}. {why}"
        )
    }
}

/// **The boot's reconcile of the supply list and the shipped declarations**, with
/// the day the boot states: the instance's, the way every other boot pass stamps
/// one. The build's list is an argument so a case can hand it a renamed record.
pub async fn reconcile_claims_supply(
    writer: &jojobot_adapters::writer::Writer,
    store: &Dolt,
    supplied: &jojobot_domain::memory::owned::Provisions,
    memory: &dyn Memory,
    clock: &Clock,
) -> Result<usize, jojobot_adapters::claims_import::ClaimsImportError> {
    let stored_kinds = memory
        .declared_kinds()
        .await
        .map_err(|e| jojobot_adapters::claims_import::ClaimsImportError::Store(e.to_string()))?;
    jojobot_adapters::claims_import::reconcile_with_kind_table(
        writer,
        store.pool(),
        supplied,
        &effective_shipped_declarations(memory).await.map_err(|e| {
            jojobot_adapters::claims_import::ClaimsImportError::Store(e.to_string())
        })?,
        &shipped_names(),
        &stored_kinds,
        clock.now(),
        the_day_of_this_boot(memory, clock).await,
    )
    .await
}

/// **The declarations the store holds under the names this build ships.** The
/// seed has already merged the build's keys with the keys a caller added, so the
/// store's declaration is the one in force; the State is made to hold it, and a
/// shipped name the store holds no declaration for is left alone.
async fn effective_shipped_declarations(
    memory: &dyn Memory,
) -> anyhow::Result<Vec<jojobot_domain::memory::types::DeclaredType>> {
    let names: std::collections::BTreeSet<String> = shipped_declarations()
        .into_iter()
        .map(|declaration| declaration.name)
        .collect();
    let held = memory
        .declared_types()
        .await
        .map_err(|e| anyhow::anyhow!("the declarations the store holds could not be read: {e}"))?;
    Ok(held
        .into_iter()
        .filter(|declaration| names.contains(&declaration.name))
        .collect())
}

/// **Every name this build ships**, kinds and types, kept apart from the list the
/// reconcile compares so a shipped name left out of that comparison is never read
/// as a name the build dropped.
fn shipped_names() -> Vec<String> {
    jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain(jojobot_mcp::seed::shipped_types())
        .map(|declaration| declaration.name)
        .collect()
}

/// **Every kind and type this build ships**, as the claims reconcile compares them
/// with the log: the kinds with the keys they carry, then the shipped types.
fn shipped_declarations() -> Vec<jojobot_domain::memory::types::DeclaredType> {
    let mut shipped = jojobot_domain::memory::kinds::shipped_declarations();
    shipped.extend(jojobot_mcp::seed::shipped_types());
    shipped
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn a_store_nobody_answers() -> DoltMemory {
        let nowhere = sqlx::mysql::MySqlPoolOptions::new()
            .connect_lazy("mysql://root@127.0.0.1:1/nothing-is-there")
            .expect("a pool that will never answer");
        DoltMemory::open(nowhere)
    }

    /// **The server's door refuses a store with the journal off and admits one with
    /// it on**, and the flag a clone turns on is the one the door reads.
    #[tokio::test]
    async fn the_door_refuses_a_store_with_the_journal_off() {
        let store = a_store_nobody_answers();
        assert!(require_journaled(&store).is_err());
        let clone = store.clone();
        clone.start_journaling();
        assert!(require_journaled(&store).is_ok());
    }

    /// What the boot's info line says for these skipped key writes.
    fn the_line_for(names: &[String]) -> String {
        #[derive(Clone, Default)]
        struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("the sink").extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sink = Sink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || name_skipped_key_writes(names));
        let said = sink.0.lock().expect("the sink").clone();
        String::from_utf8(said).expect("text")
    }

    /// **The boot names the key writes the import skipped, in the words the upgrade
    /// gate reads.** The boot calls `name_skipped_key_writes` in its `Done` arm, so a
    /// call deleted there leaves this function unused and the lint red. The line
    /// carries the count and each name up to twenty, then says how many more, and
    /// says nothing when none were skipped.
    #[test]
    fn the_boot_names_the_skipped_key_writes_in_the_gates_words_and_within_a_bound() {
        let two = vec!["k1/mood#9".to_string(), "k1/hair#3".to_string()];
        let said = the_line_for(&two);
        assert!(said.contains(SKIPPED_KEY_WRITES_LINE), "{said}");
        assert!(
            said.contains("k1/mood#9") && said.contains("k1/hair#3"),
            "{said}"
        );
        assert!(said.contains("count=2"), "{said}");

        let many: Vec<String> = (1..=25).map(|n| format!("k1/key#{n}")).collect();
        let said = the_line_for(&many);
        assert!(
            said.contains("k1/key#20, and 5 more"),
            "the twentieth is the last named: {said}"
        );
        assert!(!said.contains("k1/key#21"), "the 21st is not named: {said}");
        assert!(said.contains("count=25"), "{said}");

        assert_eq!(the_line_for(&[]), "", "no skipped write, no line");
    }
    use jojobot_domain::memory::testing::InMemoryMemory;
    use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

    /// **The supply list reconcile tells a refusal from a retry by the same
    /// words as the import**: a refused batch does not heal on a restart there
    /// either, so its line names a build that imports the row and not a retry.
    #[test]
    fn the_supply_reconcile_tells_a_refusal_from_a_retry_by_the_same_words() {
        use jojobot_adapters::claims_import::ClaimsImportError as Why;
        let refused = supply_reconcile_failure(&Why::Refused("a handle nothing binds".into()));
        assert!(!refused.contains("the next start tries again"), "{refused}");
        assert!(
            refused.contains("a build that imports this row"),
            "{refused}"
        );
        let store = supply_reconcile_failure(&Why::Store("connection lost".into()));
        assert!(store.contains("the next start tries again"), "{store}");
    }

    /// **A failure to reach the store says a restart tries again; a row the import
    /// will not take says a restart fails the same way and what to do instead.**
    /// The step is to report the line: the fix is a build that imports the row,
    /// and no line tells anyone to change production rows (rule 796).
    #[test]
    fn the_import_failure_line_tells_a_retry_from_a_row_that_needs_a_build() {
        use jojobot_adapters::claims_import::ClaimsImportError as Why;
        let retry = "the next start tries again";
        for why in [Why::Store("connection lost".into()), Why::Indeterminate] {
            let line = claims_import_failure(&why);
            assert!(line.contains(retry), "{line}");
        }
        let data = [
            Why::Unmappable(
                "claim person:homer/f1 holds a metadata row under mood, which no event carries"
                    .into(),
            ),
            Why::Unmappable(
                "merge numbers must run 1, 2, 3 without a gap: expected 3, found 5".into(),
            ),
            Why::Findings {
                count: 1,
                rows: "fact person:homer/f2: a derived_from nobody holds".into(),
            },
            Why::Log("an event this build cannot read".into()),
            Why::Refused("the ledger refused the batch: a handle nothing binds".into()),
        ];
        for why in &data {
            let line = claims_import_failure(why);
            assert!(!line.contains(retry), "a restart cannot heal this: {line}");
            assert!(line.contains("fails the same way"), "{line}");
            assert!(line.contains("Report this line"), "{line}");
            let fix = match why {
                Why::Log(_) => "a build that reads it",
                _ => "a build that imports this row",
            };
            assert!(line.contains(fix), "the step is a build: {line}");
            // Whole words, so a step that says "edit" is caught and a word that
            // merely contains one is not.
            let lowered = line.to_lowercase();
            let words: Vec<&str> = lowered
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect();
            for forbidden in ["delete", "remove", "edit"] {
                assert!(
                    !words.contains(&forbidden),
                    "no step changes production rows ({forbidden}): {line}"
                );
            }
            assert!(
                line.contains(&why.to_string()),
                "the line carries the row: {line}"
            );
        }
    }

    /// Queue admission survives the caller; the search signal must survive too.
    #[tokio::test]
    async fn a_cancelled_session_append_stays_findable_through_the_assembled_stack() {
        use jojobot_adapters::counted_rails::CountedSessions;
        use jojobot_domain::mailbox::testing::InMemoryMailboxes;
        use jojobot_domain::memory::search::{Hit, SearchQuery};
        use jojobot_domain::session::testing::InMemorySessions;
        use jojobot_domain::session::{NewEntry, NewSession, Sid};
        use std::future::Future;

        let (_, indexed) =
            assemble_memory(Arc::new(InMemoryMemory::booted()), Provisions::default())
                .await
                .unwrap();
        let writer = indexed.writer();
        let bare = Arc::new(InMemorySessions::new());
        let counted = Arc::new(CountedSessions::new(bare.clone()));
        let wired = assemble_ports(
            indexed,
            Arc::new(InMemoryMailboxes::knowing_any_owner()),
            counted.clone(),
            bare.write_stamp(),
            Clock::Real,
        );
        wired.sessions_image.rebuild().await.unwrap();
        let run = wired
            .sessions
            .begin(NewSession {
                bot: EntityId("bot:alpha".into()),
                sid: Sid("ab12".into()),
                focus: "cobalt".into(),
                started_at: jiff::Timestamp::UNIX_EPOCH,
                timezone: None,
                started_on: None,
                id: None,
                key_hash: None,
            })
            .await
            .unwrap();
        wired
            .sessions
            .append(&run.id, NewEntry::manual("cobalt", run.started_at, None))
            .await
            .unwrap();
        wired.sessions_indexed.rebuild().await.unwrap();
        let query = |word| SearchQuery {
            asked_by: Some(run.bot.clone()),
            ..SearchQuery::text(word)
        };
        assert_eq!(
            wired.search.search(&query("cobalt")).await.unwrap().len(),
            1
        );
        assert!(
            wired
                .search
                .search(&query("periwinkle"))
                .await
                .unwrap()
                .is_empty()
        );

        counted.calls.hang_after_next("set_timezone");
        let first = {
            let sessions = wired.sessions.clone();
            let id = run.id.clone();
            tokio::spawn(async move { sessions.set_timezone(&id, Some("UTC")).await })
        };
        counted.calls.hung().await;
        let before = writer.submitted_jobs();
        let mut append = Box::pin(wired.sessions.append(
            &run.id,
            NewEntry::manual("periwinkle", run.started_at, None),
        ));
        std::future::poll_fn(|cx| {
            assert!(append.as_mut().poll(cx).is_pending());
            assert_eq!(writer.submitted_jobs(), before + 1, "append is accepted");
            std::task::Poll::Ready(())
        })
        .await;
        drop(append);
        counted.calls.release_hung();
        first.await.unwrap().unwrap();
        writer.drain().await;

        let held = wired.sessions.read_session(&run.id).await.unwrap();
        assert_eq!(held.entries.last().unwrap().text, "periwinkle");
        let hits = wired.search.search(&query("periwinkle")).await.unwrap();
        assert!(matches!(hits.as_slice(), [Hit::Session { session, .. }] if session == &run.id));
        assert!(
            wired
                .search
                .search(&query("cobalt"))
                .await
                .unwrap()
                .iter()
                .any(|hit| matches!(hit, Hit::Session { session, .. } if session == &run.id))
        );
        // A completed edit remains an ordinary, independently published write.
        wired
            .sessions
            .amend_last(&run.id, "cerulean")
            .await
            .unwrap();
        let hits = wired.search.search(&query("cerulean")).await.unwrap();
        assert!(matches!(hits.as_slice(), [Hit::Session { session, .. }] if session == &run.id));
    }

    /// Whether `now` is within five minutes of a midnight in UTC or in either zone
    /// the cases choose from.
    fn near_a_day_boundary(now: jiff::Timestamp) -> bool {
        const MARGIN: i64 = 300;
        ["UTC", "Pacific/Kiritimati", "Pacific/Pago_Pago"]
            .into_iter()
            .any(|name| {
                let zone = jiff::tz::TimeZone::get(name).expect("a zone this build resolves");
                let local = now.to_zoned(zone);
                let into_the_day = i64::from(local.hour()) * 3600
                    + i64::from(local.minute()) * 60
                    + i64::from(local.second());
                !(MARGIN..=86_400 - MARGIN).contains(&into_the_day)
            })
    }

    /// **The helper keeps off the turn of a day**: just either side of a midnight in
    /// UTC, in the zone fourteen hours ahead and in the one eleven behind it waits,
    /// and in mid-morning UTC it does not.
    #[test]
    fn a_zone_case_keeps_off_the_turn_of_a_day() {
        let at = |text: &str| text.parse::<jiff::Timestamp>().expect("a moment");
        for (when, near, why) in [
            ("2026-11-08T23:58:00Z", true, "UTC midnight, before"),
            ("2026-11-08T00:01:00Z", true, "UTC midnight, after"),
            ("2026-11-08T10:02:00Z", true, "the zone ahead turns"),
            ("2026-11-08T11:03:00Z", true, "the zone behind turns"),
            ("2026-11-08T05:30:00Z", false, "mid-morning UTC"),
        ] {
            assert_eq!(near_a_day_boundary(at(when)), near, "{why}");
        }
    }

    /// **The zone that is a different day from UTC right now**, chosen at run time:
    /// one zone fourteen hours ahead and one eleven behind cannot both share
    /// UTC's day at any moment.
    fn a_zone_on_another_day_than_utc() -> (&'static str, jiff::civil::Date) {
        // **Not within five minutes of a midnight in any of the three zones**: the
        // case reads the clock again after this, and a day that turned between the
        // two readings would give the case two days to compare.
        while near_a_day_boundary(jiff::Timestamp::now()) {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        let now = jiff::Timestamp::now();
        let utc = now.to_zoned(jiff::tz::TimeZone::UTC).date();
        ["Pacific/Kiritimati", "Pacific/Pago_Pago"]
            .into_iter()
            .map(|name| {
                let zone = jiff::tz::TimeZone::get(name).expect("a zone this build resolves");
                (name, now.to_zoned(zone).date())
            })
            .find(|(_, day)| *day != utc)
            .expect("one of the two zones is on another day")
    }

    /// **A boot stamps the instance's day, not UTC's**, so an evening boot in a
    /// zone behind UTC does not stamp tomorrow. With no zone on the instance the
    /// day is UTC's.
    #[tokio::test]
    async fn the_day_a_boot_stamps_is_the_instances_and_utc_when_it_holds_none() {
        let (zone, instances_day) = a_zone_on_another_day_than_utc();
        let utc_day = Clock::Real.today_in(&jiff::tz::TimeZone::UTC);
        let memory = InMemoryMemory::booted();
        assert_eq!(
            the_day_of_this_boot(&memory, &Clock::Real).await,
            utc_day,
            "no zone on the instance: UTC's day"
        );

        let instance = EntityId::person(jojobot_domain::memory::INSTANCE_RECORD);
        memory
            .add_entity(NewEntity::new(instance.clone(), "Instance", "test"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        memory
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                fields: std::collections::BTreeMap::from([(
                    "timezone".to_string(),
                    zone.to_string(),
                )]),
                ..NewFact::about(instance, "the operator's zone", date(2026, 9, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        assert_ne!(instances_day, utc_day, "the case needs two different days");
        assert_eq!(
            the_day_of_this_boot(&memory, &Clock::Real).await,
            instances_day,
            "the instance holds {zone}: its day"
        );
    }

    /// **The boot's reconcile retires a renamed address on the instance's day**, not
    /// on the UTC day of the clock. The build's first list supplies `view:loops`; a
    /// later one supplies the same record as `view:board`, and the instance holds a
    /// zone whose day is not UTC's now.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_reconcile_retires_a_renamed_address_on_the_instances_day() {
        use jojobot_adapters::claims_import::import_claims_once;
        use jojobot_adapters::claims_log::codec;
        use jojobot_adapters::dolt::memory::DoltMemory;
        use jojobot_adapters::testing::{Scratch, free_port};
        use jojobot_adapters::writer::Writer;
        use jojobot_domain::log::claims::ClaimEvent;
        use jojobot_domain::memory::owned::{Provision, Provisions};
        use jojobot_domain::memory::{Entity, EntityKind};

        let view = |handle: &str, first: Option<&str>| {
            let record = Provision::record(
                Entity {
                    folded_names: Vec::new(),
                    id: EntityId(handle.to_string()),
                    kind: EntityKind::VIEW,
                    name: "The loops view".into(),
                    aliases: Vec::new(),
                    source: "jojobot".into(),
                    crm: None,
                    parent: None,
                    boot: Default::default(),
                    merged_into: None,
                    badge: None,
                    archived: None,
                },
                std::collections::BTreeMap::new(),
            );
            Provisions::new(vec![match first {
                Some(first) => record.first_supplied_as(first),
                None => record,
            }])
        };
        let (zone, instances_day) = a_zone_on_another_day_than_utc();
        let utc_day = Clock::Real.today_in(&jiff::tz::TimeZone::UTC);
        assert_ne!(instances_day, utc_day, "the case needs two different days");
        let memory = InMemoryMemory::booted();
        let instance = EntityId::person(jojobot_domain::memory::INSTANCE_RECORD);
        memory
            .add_entity(NewEntity::new(instance.clone(), "Instance", "test"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        memory
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                fields: std::collections::BTreeMap::from([(
                    "timezone".to_string(),
                    zone.to_string(),
                )]),
                ..NewFact::about(instance, "the operator's zone", date(2026, 9, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");

        let scratch = Scratch::new("reconcile-instance-day");
        let (mut store, _) = Dolt::ready(&scratch.0, free_port())
            .await
            .expect("the store comes up");
        jojobot_domain::memory::kinds::seed(&DoltMemory::open(store.pool().clone()))
            .await
            .expect("the kinds are seeded");
        import_claims_once(
            &Writer::default(),
            store.pool(),
            &view("view:loops", None),
            Clock::Real.now(),
        )
        .await
        .expect("the import runs");
        reconcile_claims_supply(
            &Writer::default(),
            &store,
            &view("view:board", Some("view:loops")),
            &memory,
            &Clock::Real,
        )
        .await
        .expect("the rename reconciles");

        let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
        )
        .fetch_all(store.pool())
        .await
        .expect("the log is readable");
        let mut retired_on = Vec::new();
        for payload in payloads {
            let batch: serde_json::Value =
                serde_json::from_slice(&payload).expect("a stored batch");
            for member in batch[5].as_array().expect("a batch holds its members") {
                let bytes: Vec<u8> = member
                    .as_array()
                    .expect("a member is bytes")
                    .iter()
                    .map(|byte| byte.as_u64().expect("a byte") as u8)
                    .collect();
                if let Some(event) = codec::decode_own(&bytes).expect("every stored event reads")
                    && let ClaimEvent::AddressRetired { address, day, .. } = event.payload
                    && address == "view:loops"
                {
                    retired_on.push(day);
                }
            }
        }
        assert_eq!(
            retired_on,
            vec![instances_day],
            "the boot retires the old spelling on {zone}'s day, not on UTC's {utc_day}"
        );
        store.stop().await;
    }

    /// **Every layer above the fold forwards `has_prose`**, so the stack the
    /// binary serves through never reads a whole document for it. No image is
    /// held, so the fold passes the question to the store beneath: a layer that
    /// did not forward would answer with the default, which reaches the store
    /// as `scan_entity`.
    #[tokio::test]
    async fn has_prose_reaches_the_store_through_the_assembled_stack_without_a_scan() {
        let counted = Arc::new(jojobot_adapters::counted::Counted::new(Arc::new(
            InMemoryMemory::booted(),
        )));
        let resolved: Arc<dyn Memory> = counted.clone();
        let (_folded, indexed) = assemble_memory(resolved, Provisions::default())
            .await
            .expect("index opens");
        let milhouse = EntityId::person("person:milhouse");
        counted
            .add_entity(NewEntity::new(milhouse.clone(), "Milhouse", "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        counted
            .set_prose(&milhouse, "Milhouse lives next door.", None)
            .await
            .expect("the page is set");
        counted.reset();

        assert!(indexed.has_prose(&milhouse).await.expect("has_prose ok"));
        let seen = counted.seen();
        assert_eq!(seen.get("has_prose"), Some(&1), "{seen:?}");
        assert_eq!(seen.get("scan_entity"), None, "{seen:?}");
    }

    /// **`Folded` genuinely sits inside the whole assembled stack — it is not
    /// merely forwarding to a store that happens to hold the right answer
    /// anyway.** A value-only check here would pass even if `assemble_memory`
    /// dropped `Folded` from the chain entirely: the store underneath still has
    /// the right data either way. What proves the fold is in the live write path
    /// is its own change count (`write_summary`): a write made THROUGH the whole
    /// assembled stack moves it, and a write made AROUND the stack, straight to
    /// the bare store, does not, because only a write the fold made counts.
    #[tokio::test]
    async fn a_write_through_the_assembled_stack_reaches_the_fold_underneath() {
        let bare = Arc::new(InMemoryMemory::booted());
        let resolved: Arc<dyn Memory> = bare.clone();
        let (folded, indexed) = assemble_memory(resolved, Provisions::default())
            .await
            .expect("index opens");
        // The boot fills the image; a fold nobody filled sends every read to
        // the store, and the staleness below would prove nothing.
        folded.rebuild().await.expect("the image fills");

        let alpha = EntityId::person("person:alpha");
        let before = folded.write_summary().await.expect("the summary reads");
        indexed
            .add_entity(NewEntity::new(alpha.clone(), "Alpha", "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
        indexed
            .capture(NewFact {
                fields: std::collections::BTreeMap::from([(
                    "due_on".to_string(),
                    "2026-09-14".to_string(),
                )]),
                derived: ["due_on".to_string()].into_iter().collect(),
                ..NewFact::about(
                    alpha.clone(),
                    "wired through the whole stack",
                    date(2026, 9, 1),
                )
            })
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        let through = folded.write_summary().await.expect("the summary reads");
        assert_ne!(
            before, through,
            "a write through the outermost assembled port must move the fold's own change count"
        );

        assert_eq!(
            folded
                .fields(&alpha)
                .await
                .expect("fields ok")
                .get("due_on"),
            Some(&"2026-09-14".to_string()),
            "a write through the outermost assembled port must reach the fold beneath it"
        );

        // Straight to the bare store, around `indexed`, `Mentioning` and
        // `folded` alike — the shape a second writer would take.
        bare.capture(NewFact {
            fields: std::collections::BTreeMap::from([(
                "due_on".to_string(),
                "2026-09-21".to_string(),
            )]),
            derived: ["due_on".to_string()].into_iter().collect(),
            ..NewFact::about(
                alpha.clone(),
                "written around the whole stack",
                date(2026, 9, 8),
            )
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

        assert_eq!(
            through,
            folded.write_summary().await.expect("the summary reads"),
            "a write around the stack is no write of the fold's, so it moves nothing the fold \
             counts: the count moves only for a write that went through the fold"
        );
    }

    /// **The images of mail and runs sit inside the whole assembled stack.** A
    /// filled image answers from memory, so a write made AROUND the stack,
    /// straight to the bare store, is invisible to a read through the outermost
    /// port; and a write made THROUGH it is visible. The first alone would pass
    /// on a stack that dropped the image and the second alone on one that never
    /// read the store, so the pair is the proof.
    #[tokio::test]
    async fn mail_and_runs_are_held_in_memory_inside_the_assembled_stack() {
        use jojobot_domain::mailbox::testing::InMemoryMailboxes;
        use jojobot_domain::mailbox::{MailboxName, Mailboxes, NewMessage};
        use jojobot_domain::session::testing::InMemorySessions;
        use jojobot_domain::session::{NewSession, Sessions, Sid};

        jojobot_domain::memory::kinds::load_shipped();
        let bare: Arc<dyn Memory> = Arc::new(InMemoryMemory::booted());
        let (folded, indexed) = assemble_memory(bare, Provisions::default())
            .await
            .expect("index opens");
        folded.rebuild().await.expect("the memory image fills");
        let mail = Arc::new(InMemoryMailboxes::knowing_any_owner());
        let runs = Arc::new(InMemorySessions::new());
        let wired = assemble_ports(
            indexed,
            mail.clone(),
            runs.clone(),
            runs.write_stamp(),
            Clock::Real,
        );
        wired.mail_image.rebuild().await.expect("the board fills");
        wired.sessions_image.rebuild().await.expect("the runs fill");

        let new_run = |id: &str, sid: &str| NewSession {
            bot: EntityId("bot:gamma".into()),
            sid: Sid(sid.into()),
            id: Some(jojobot_domain::session::SessionId(id.into())),
            key_hash: None,
            focus: "a sitting".into(),
            started_at: "2026-01-01T00:00:00Z".parse().expect("a fixed instant"),
            timezone: None,
            started_on: None,
        };
        let post = |body: &str| NewMessage {
            mailbox: MailboxName("gamma".into()),
            body: body.into(),
            subject: None,
            sender: "delta".into(),
            sent_at: "2026-01-01T00:00:00Z".parse().expect("a fixed instant"),
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        };

        // Through the stack: both are visible from the outermost port.
        wired
            .mailboxes
            .create_mailbox(
                &MailboxName("gamma".into()),
                &EntityId("bot:gamma".into()),
                None,
            )
            .await
            .expect("create ok")
            .written()
            .expect("not blocked");
        wired
            .mailboxes
            .post_message(post("through the stack"))
            .await
            .expect("post ok")
            .written()
            .expect("not blocked");
        wired
            .sessions
            .begin(new_run("through", "th01"))
            .await
            .expect("begin ok");
        assert_eq!(
            wired.mailboxes.scan_messages().await.expect("scan").len(),
            1,
            "a post through the outermost port is visible from it"
        );
        assert_eq!(
            wired.sessions.all_sessions().await.expect("list").len(),
            1,
            "a run begun through the outermost port is visible from it"
        );

        // Around the stack, straight to the bare stores: the images answer.
        mail.post_message(post("around the stack"))
            .await
            .expect("post ok")
            .written()
            .expect("not blocked");
        runs.begin(new_run("around", "ar01"))
            .await
            .expect("begin ok");
        assert_eq!(
            wired.mailboxes.scan_messages().await.expect("scan").len(),
            1,
            "the board is answered from memory, so a write around the stack is not seen"
        );
        assert_eq!(
            wired.sessions.all_sessions().await.expect("list").len(),
            1,
            "the runs are answered from memory, so a write around the stack is not seen"
        );
    }
}
