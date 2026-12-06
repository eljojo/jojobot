//! **Test support for the suites that spawn a real store.**
//!
//! It is a module of the library rather than a helper beside one suite because
//! the thing it hands out — a port — is shared by every process on the
//! machine, and a helper copied into each suite is a rule each copy can drift
//! from. That drift is what this file exists to end: the same defect was
//! repaired three times in three copies, and the copy nobody repaired is the
//! one two runs meet on.
//!
//! **The ports come from `jojobot-ports`**, the one arbiter the rooms draw from
//! as well. This file once kept a scheme of its own over the same range as the
//! rooms', and a room and a store test were then offered one port at the same
//! moment.

/// **A port no other claimer anywhere will be given**, held for the rest of
/// this process and with nothing bound to it: the caller's server binds it
/// next. The claim lasts as long as the process, so however many tests it runs
/// none is offered the same port twice.
///
/// A range with no port left is a test that cannot start, and this says so in
/// the arbiter's own words. It returns a bare port because every caller wants
/// one and has nowhere to put an error.
///
/// **It also installs the store log sink** ([`install_store_log_sink`]): every
/// test that starts a store claims a port first, so this is the one call they
/// all make, and none has to remember a second.
pub fn free_port() -> u16 {
    install_store_log_sink();
    jojobot_ports::claim_for_life()
        .unwrap_or_else(|refusal| panic!("no port can be claimed for this test: {refusal}"))
}

/// **A scratch path that no other call, in this process or in any other, is
/// given.** `name` says what it is for; the pid and a number drawn from a counter
/// make the path this call's own, so two tests that ask for the same name get two
/// directories. **A path named for the process alone is shared by every test in
/// it**, and two real stores on one data directory fail only when both run, which
/// reads as load. The path is not created: the caller makes it and removes it.
pub fn scratch_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(jojobot_ports::scratch::name(name))
}

/// **The step a boot takes after the schema**: load the kinds this build ships, from
/// the build's own list, so handles can be parsed. No store is asked and no kind row
/// is written.
///
/// A suite that stands a rail up is standing up a process, and a process that
/// never seeded cannot read a handle at all — which is the refusal a caller
/// meets and not a state a suite should be in silently. Opening a store does
/// not do this, deliberately: a load hidden inside `open` would make a suite
/// that touches memory look seeded while one that touches only the mail rail
/// does not. A [`TestStore`] seeds the kinds itself.
pub async fn booted(_pool: &sqlx::MySqlPool) {}

/// A directory of this run's own, removed when it is done. Named for the case
/// that asks for it, through [`scratch_path`].
pub struct Scratch(pub std::path::PathBuf);

impl Scratch {
    pub fn new(what: &str) -> Self {
        let path = scratch_path(&format!("jojobot-contract-{what}"));
        std::fs::create_dir_all(&path).expect("a scratch directory");
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn metadata(
    pool: &sqlx::MySqlPool,
    query: &'static str,
) -> Vec<std::collections::BTreeMap<String, Option<String>>> {
    use sqlx::{Column, Row};
    sqlx::query(query)
        .fetch_all(pool)
        .await
        .expect("the schema metadata reads")
        .into_iter()
        .map(|row| {
            row.columns()
                .iter()
                .map(|column| {
                    (
                        column.name().to_owned(),
                        row.try_get::<Option<String>, _>(column.name())
                            .expect("metadata cells are strings or NULL"),
                    )
                })
                .collect()
        })
        .collect()
}

/// The sorted schema metadata used by the cut recorder and the baseline golden.
pub async fn schema_metadata(pool: &sqlx::MySqlPool) -> serde_json::Value {
    use serde_json::json;
    let tables = metadata(
        pool,
        "SELECT table_name, engine, table_collation
         FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name",
    )
    .await;
    let columns = metadata(
        pool,
        "SELECT table_name, column_name, CAST(ordinal_position AS CHAR) AS ordinal_position,
                column_type, is_nullable, CAST(column_default AS CHAR) AS column_default,
                extra, collation_name
         FROM information_schema.columns c
         WHERE table_schema = DATABASE()
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name, c.ordinal_position",
    )
    .await;
    let indexes = metadata(
        pool,
        "SELECT table_name, index_name, CAST(non_unique AS CHAR) AS non_unique,
                CAST(seq_in_index AS CHAR) AS seq_in_index, column_name,
                CAST(sub_part AS CHAR) AS sub_part, collation, index_type
         FROM information_schema.statistics s
         WHERE table_schema = DATABASE()
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name, index_name, s.seq_in_index",
    )
    .await;
    json!({"tables": tables, "columns": columns, "indexes": indexes})
}

/// **How long a case that is not about connection speed lets a pool take to
/// hand out a connection while its store starts.** As long as a store is given
/// to answer at all.
const UNHURRIED: std::time::Duration = std::time::Duration::from_secs(30);

/// **Start a store for a case that is about something other than how fast a pool
/// opens a connection.** [`Dolt::start`] gives the pool a probe's window, a fifth
/// of a second, and the proof query that follows runs on that pool. A loaded
/// machine can exceed it without anything being wrong with the case, and the
/// start then fails with a pool timeout. This is the same start with the window
/// a store has to answer in.
pub async fn start_unhurried(
    data_dir: &std::path::Path,
    port: u16,
) -> Result<crate::dolt::Dolt, crate::dolt::StartError> {
    crate::dolt::Dolt::start_acquiring_within(data_dir, port, UNHURRIED).await
}

/// **Install the log sink a test that starts a store reads its refusals from.**
/// Idempotent, and the process's one global subscriber: a second call, from any
/// thread, finds the first one's. `free_port` calls it, because a test that
/// claims a port is about to start a store.
pub fn install_store_log_sink() {
    let _ = crate::log_capture::log_sink();
}

/// **Everything the sink has kept so far**, process-wide, for a test that asserts
/// on what the store's refusal logged.
pub fn store_log() -> String {
    crate::log_capture::log_sink().text()
}

/// **A database of its own on this store, already migrated.**
///
/// The same database `store.database(name)` followed by `migrate::run` leaves,
/// restored from a template instead of migrated from nothing. A fresh
/// migration of the whole chain costs most of a second, and a suite that
/// starts a store per case pays it per case; a restore costs a few hundredths.
/// **It is for a case that wants the finished schema.** A case that is about a
/// migration, or that needs an empty database to start from, keeps
/// `store.database`.
///
/// The kinds are not seeded: a case seeds them or does not, exactly as it did
/// after a fresh migration. A `migrate::run` after this applies nothing, and
/// stays worth keeping as a live check that the template is whole.
pub async fn migrated_database(
    store: &crate::dolt::Dolt,
    name: &str,
) -> Result<sqlx::MySqlPool, crate::dolt::StartError> {
    let backup = template().await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CALL DOLT_BACKUP('restore', 'file://{}', '{name}')",
        backup.display()
    )))
    .execute(store.pool())
    .await
    .map_err(|e| crate::dolt::StartError::Spawn(e.to_string()))?;
    store.database(name).await
}

/// The template backup of this process, built on first use.
async fn template() -> Result<&'static std::path::PathBuf, crate::dolt::StartError> {
    static TEMPLATE: tokio::sync::OnceCell<std::path::PathBuf> = tokio::sync::OnceCell::const_new();
    TEMPLATE.get_or_try_init(build_template).await
}

/// **Start the run `run` of the bot `bot` in `writer`'s sessions log**, where every run begun
/// since sessions moved to the log lives and where a write's run is named. `bot` is the handle
/// or the stored key the State resolves.
pub async fn start_run(writer: &crate::writer::Writer, run: &str, bot: &str) {
    use jojobot_domain::log::sessions::{SessionEvent, Started};
    let sessions = jojobot_domain::log::command::Log::new(writer.family_port(), "sessions")
        .serialised_by(writer.serial());
    let bot = sessions
        .read(|view| view.claims.resolve(bot).cloned())
        .expect("the State is lent")
        .expect("the bot resolves");
    let started = SessionEvent::SessionStarted(Started {
        run: jojobot_domain::log::RunId(run.into()),
        card: jojobot_domain::log::SessionCardId(format!("card-{run}")),
        bot,
        focus: "a case".into(),
        started_at: jiff::Timestamp::now(),
        timezone: None,
        started_on: None,
    });
    sessions
        .execute(
            None,
            jiff::Timestamp::now(),
            jojobot_domain::log::projection::Member::Sessions,
            move |_| {
                Ok::<_, jojobot_domain::session::SessionError>(
                    jojobot_domain::log::command::Prepared {
                        events: vec![started],
                        answer: ((), String::new()),
                    },
                )
            },
        )
        .await
        .expect("the run starts");
}

/// **A migrated database of its own on the one store this test binary shares.**
///
/// The store starts on the first call and serves every case after it, so a
/// binary of fifty cases starts one server and not fifty. **Isolation is the
/// database**: each call restores the template under a name no other call in the
/// process gets, and hands back a pool that reaches that database only, so a row
/// one case writes is invisible to every other case. `label` says what the case
/// is for and is part of the name.
///
/// **The server runs on a thread of its own, with a runtime of its own.** A case's
/// runtime ends with the case, and the server is tied to the thread that spawned
/// it. The pool this returns belongs to the case's runtime, and so does every
/// connection it opens.
///
/// **A case that needs a server of its own keeps `Dolt::start`:** one that stops or
/// restarts the store, reads its stderr or its log, asserts on its port or its
/// data directory, or is about a migration. A case that stopped the shared store
/// would break every case after it, which is why none can.
pub async fn shared_database(label: &str) -> Result<sqlx::MySqlPool, crate::dolt::StartError> {
    use crate::dolt::StartError;
    use sqlx::Connection;
    static NUMBER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let name = format!(
        "{}_{}",
        label.replace(|c: char| !c.is_ascii_alphanumeric(), "_"),
        NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let url = crate::dolt::server_url(shared_port());
    let backup = template().await?;
    let mut admin = sqlx::MySqlConnection::connect(&url)
        .await
        .map_err(|e| StartError::Spawn(e.to_string()))?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CALL DOLT_BACKUP('restore', 'file://{}', '{name}')",
        backup.display()
    )))
    .execute(&mut admin)
    .await
    .map_err(|e| StartError::Spawn(e.to_string()))?;
    let _ = admin.close().await;
    sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(UNHURRIED)
        .connect(&format!("{url}/{name}"))
        .await
        .map_err(|e| StartError::Spawn(e.to_string()))
}

/// The schema emitted by the deployed cut's recorder, with no rows.
pub const RECORDED_CUT_SCHEMA: &str = include_str!("testing/fixtures/cut-schema.sql");

/// A baseline database with the recorded legacy tables that an import reads.
pub async fn legacy_import_database(
    label: &str,
) -> Result<sqlx::MySqlPool, crate::dolt::StartError> {
    let pool = shared_database(label).await?;
    legacy_import_tables(&pool)
        .await
        .map_err(|error| crate::dolt::StartError::Spawn(error.to_string()))?;
    Ok(pool)
}

/// Recorded legacy tables for a fixture on an owned pool. Existing tables stay
/// untouched so a case can keep a damaged table for an import refusal.
pub async fn legacy_import_tables(pool: &sqlx::MySqlPool) -> Result<(), sqlx::Error> {
    let existing: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE()",
    )
    .fetch_all(pool)
    .await?;
    let manifest: serde_json::Value = serde_json::from_str(include_str!(
        "dolt/migrate/fixtures/baseline-1.manifest.json"
    ))
    .expect("the recorded cut manifest");
    let excluded = manifest["excluded_tables"]
        .as_array()
        .expect("the legacy table names");
    for statement in split_sql_statements(RECORDED_CUT_SCHEMA) {
        let table = statement
            .strip_prefix("CREATE TABLE `")
            .and_then(|rest| rest.split_once('`'))
            .expect("the recorder emits SHOW CREATE TABLE")
            .0;
        if excluded.iter().any(|name| name.as_str() == Some(table))
            && !existing.iter().any(|name| name == table)
        {
            sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

/// The port of the store this process shares, started on first use.
fn shared_port() -> u16 {
    static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    *PORT.get_or_init(|| {
        let (told, heard) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("shared-store".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for the shared store");
                runtime.block_on(async move {
                    let root = std::env::temp_dir()
                        .join(format!("{SHARED_DIR_PREFIX}{}", std::process::id()));
                    sweep_dead_templates();
                    std::fs::create_dir_all(&root).expect("a directory for the shared store");
                    remove_template_at_exit(root.clone());
                    let store = start_unhurried(&root, free_port()).await;
                    let _ = told.send(
                        store
                            .as_ref()
                            .map(|store| store.port())
                            .map_err(|e| e.to_string()),
                    );
                    // **Held here for the life of the process**: dropping it would
                    // kill the server under the cases that still use it.
                    let _store = store;
                    std::future::pending::<()>().await
                })
            })
            .expect("a thread for the shared store");
        heard
            .recv()
            .expect("the shared store thread answers")
            .unwrap_or_else(|why| panic!("the shared store did not start: {why}"))
    })
}

/// **Open the ledgers of a writer over a database now**, as the boot does before
/// anything serves, so a fold on this writer reads the claims State from its first
/// read and not from its first write. The database holds the claims import
/// ([`TestStore::open`]) before this runs.
pub async fn open_seam(writer: &crate::writer::Writer, pool: &sqlx::MySqlPool) {
    writer
        .open_ledgers(pool)
        .await
        .expect("the ledgers open over the imported log");
}

/// **A rendering with the moments of entity writes taken out.** The State dates an
/// entity write by the moment its decision was made and the store's version row by a
/// later read of the clock, so a case that holds the two to one answer compares them
/// without those moments: the `written_at` of a version and the `newest` change of a
/// thing. **Every other moment stays**, the per-key moments of a field among them, so
/// a wrong age of a key or a wrong order of versions still shows. A moment is a day,
/// a `T`, a time of day and a `Z`.
pub fn without_stamps(rendered: &str) -> String {
    let bytes = rendered.as_bytes();
    let digits = |from: usize, count: usize| {
        bytes
            .get(from..from + count)
            .is_some_and(|run| run.iter().all(u8::is_ascii_digit))
    };
    let mut out = String::with_capacity(rendered.len());
    let mut at = 0;
    while at < bytes.len() {
        let moment = digits(at, 4)
            && bytes.get(at + 4) == Some(&b'-')
            && digits(at + 5, 2)
            && bytes.get(at + 7) == Some(&b'-')
            && digits(at + 8, 2)
            && bytes.get(at + 10) == Some(&b'T')
            && (rendered[..at].ends_with("written_at: Some(")
                || rendered[..at].ends_with("newest: Some("));
        if moment {
            let mut end = at + 11;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || b":.".contains(&bytes[end]))
            {
                end += 1;
            }
            if bytes.get(end) == Some(&b'Z') {
                out.push_str("<moment>");
                at = end + 1;
                continue;
            }
        }
        let Some(ch) = rendered[at..].chars().next() else {
            break;
        };
        out.push(ch);
        at += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod stamps {
    use super::without_stamps;

    #[test]
    fn the_moment_of_a_version_or_a_newest_change_is_taken_out_and_no_other_is() {
        assert_eq!(
            without_stamps(
                "EntityVersion { written_at: Some(2026-11-23T09:17:48.095596178Z), day 2026-11-23 } \
                 FieldAges { newest: Some(2026-11-23T09:17:49Z), keys: {\"mood\": 2026-11-23T09:17:50Z} }"
            ),
            "EntityVersion { written_at: Some(<moment>), day 2026-11-23 } \
             FieldAges { newest: Some(<moment>), keys: {\"mood\": 2026-11-23T09:17:50Z} }"
        );
        assert_eq!(
            without_stamps("é written_at: Some(2026-11-23T09:17Z)é"),
            "é written_at: Some(<moment>)é"
        );
        assert_eq!(
            without_stamps("written_at: Some(2026-11-23T09:17"),
            "written_at: Some(2026-11-23T09:17"
        );
    }
}

/// The claims import on a pool, on a writer of its own that is drained before it
/// returns.
async fn try_import_claims(
    pool: &sqlx::MySqlPool,
    supplied: &jojobot_domain::memory::owned::Provisions,
) -> Result<(), crate::claims_import::ClaimsImportError> {
    let at = jiff::Timestamp::from_second(1_700_000_000).expect("a moment");
    let writer = crate::writer::Writer::default();
    crate::claims_import::import_claims_once(&writer, pool, supplied, at).await?;
    writer.drain().await;
    Ok(())
}

/// **Begin a fresh log on a database that holds no rows**, as a boot does over an
/// empty store, and nothing more: no fold, no shipped declarations. A case that counts
/// the events of the log, or runs its own writer over it, starts here.
pub async fn begin_fresh_log(pool: &sqlx::MySqlPool) {
    begin_the_log(pool, &jojobot_domain::memory::owned::Provisions::default()).await;
}

/// **What the boot does after a fresh log begins and before it serves**: the State
/// holds the declarations of the kinds the build ships, because a handle is judged
/// against the kinds the State holds. The kind tables are seeded first. A case that
/// writes a thing through the port over [`begin_fresh_log`] calls this after it.
pub async fn declare_shipped_kinds_in_the_log(pool: &sqlx::MySqlPool) {
    declare_shipped_kinds_in_the_log_supplying(
        pool,
        &jojobot_domain::memory::owned::Provisions::default(),
    )
    .await;
}

/// [`declare_shipped_kinds_in_the_log`] for a log whose import holds the records
/// `supplied` names: the reconcile keeps them, where an empty list would retire them.
pub async fn declare_shipped_kinds_in_the_log_supplying(
    pool: &sqlx::MySqlPool,
    supplied: &jojobot_domain::memory::owned::Provisions,
) {
    assert!(
        settle_supply(pool, supplied).await > 0,
        "the State holds no shipped kind: the kind tables were never seeded"
    );
}

async fn begin_the_log(
    pool: &sqlx::MySqlPool,
    supplied: &jojobot_domain::memory::owned::Provisions,
) {
    let writer = crate::writer::Writer::default();
    crate::claims_import::begin_a_fresh_log_of_an_empty_store(
        &writer,
        pool,
        supplied,
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
    )
    .await
    .expect("the log begins fresh");
    writer.drain().await;
}

/// **A store over a database that holds no rows, opened the way a fresh deploy
/// opens one**: the log begins fresh, the ledgers open, and a fold reads the claims
/// State from its first read. A case seeds it by writing through
/// [`folded`](Self::folded), so every write is an event and no row is imported.
#[derive(Clone)]
pub struct TestStore {
    /// The fold over the journaled store; the writes of a case go through it.
    pub folded: std::sync::Arc<crate::fold::Folded>,
    /// The journaled store beneath the fold, for the checks that ask the store itself.
    pub store: std::sync::Arc<crate::dolt::memory::DoltMemory>,
    /// The reads of the fold's claims State, with the publication gate open.
    pub reads: jojobot_domain::log::claims::Reads,
    /// The handle the served process writes through, built by the function the boot
    /// calls, on the real clock. A case that acts out a day takes its own from
    /// [`at`](Self::at).
    pub writes: jojobot_domain::log::claims::Writes,
    /// Mail borrows and writes the same projections and serial owner as the claims handles.
    pub mail: std::sync::Arc<jojobot_domain::log::mail::Mail>,
}

impl TestStore {
    /// The writer of the fold's log.
    pub fn writer(&self) -> crate::writer::Writer {
        self.folded.writer()
    }

    /// **The memory port of the served handles over this store**: the writes the boot builds
    /// and the reads of the State they land in, for a contract that takes a port. Nothing
    /// beneath it is the store's own port.
    pub fn port(&self) -> crate::testing::log_memory::LogMemory {
        crate::testing::log_memory::LogMemory::over(self.writes.clone(), self.reads.clone())
    }

    /// The handle a case writes through when the server acts out `clock`'s day.
    pub fn at(&self, clock: jojobot_domain::clock::Clock) -> jojobot_domain::log::claims::Writes {
        crate::follower::served_writes(&self.folded.writer(), clock, &self.store.heartbeat_home())
    }

    /// A store that knows no supplied record.
    pub async fn open(pool: &sqlx::MySqlPool) -> TestStore {
        Self::knowing(pool, jojobot_domain::memory::owned::Provisions::default()).await
    }

    /// A store that knows the records the build supplies, each in the State under
    /// its supply identity, and the declarations of the kinds the build ships.
    pub async fn knowing(
        pool: &sqlx::MySqlPool,
        supplied: jojobot_domain::memory::owned::Provisions,
    ) -> TestStore {
        let store = std::sync::Arc::new(
            crate::dolt::memory::DoltMemory::open(pool.clone())
                .journaled()
                .knowing(supplied.clone()),
        );
        Self::assemble(pool, &supplied, store).await
    }

    /// A store over a journaled store the case builds itself (a clock, a wrapper),
    /// for a case that knows no supplied record.
    pub async fn over(
        pool: &sqlx::MySqlPool,
        store: std::sync::Arc<crate::dolt::memory::DoltMemory>,
    ) -> TestStore {
        Self::assemble(
            pool,
            &jojobot_domain::memory::owned::Provisions::default(),
            store,
        )
        .await
    }

    async fn assemble(
        pool: &sqlx::MySqlPool,
        supplied: &jojobot_domain::memory::owned::Provisions,
        store: std::sync::Arc<crate::dolt::memory::DoltMemory>,
    ) -> TestStore {
        booted(pool).await;
        begin_the_log(pool, supplied).await;
        assert!(
            settle_supply(pool, supplied).await > 0,
            "the State holds no shipped kind: the kind tables were never seeded"
        );
        Self::over_begun_log(pool, store).await
    }

    /// A store over a log that is already begun, as a restart finds it: the caller
    /// imported or began the log, and this opens the seam on a new fold over `store`.
    pub async fn over_begun_log(
        pool: &sqlx::MySqlPool,
        store: std::sync::Arc<crate::dolt::memory::DoltMemory>,
    ) -> TestStore {
        let folded = std::sync::Arc::new(crate::fold::Folded::new(store.clone()));
        open_seam(&folded.writer(), pool).await;
        folded.rebuild().await.expect("the image fills");
        let lender = folded
            .writer()
            .claims_lender()
            .expect("the opened ledgers hold a claims State");
        // **The publication gate is open from the first read.** The boot's gate starts
        // closed and opens when the image is published, so a case here never meets
        // the closed gate; a case about that window builds its own `Reads`.
        let reads = jojobot_domain::log::claims::Reads::new(lender, std::sync::Arc::new(|| Ok(())));
        let writes = crate::follower::served_writes(
            &folded.writer(),
            jojobot_domain::clock::Clock::Real,
            &store.heartbeat_home(),
        );
        let known = reads
            .list_entities(None)
            .await
            .expect("the mail owners read");
        let former = reads
            .former_handles()
            .await
            .expect("former mail handles read");
        crate::mail_import::import_mail_once(
            &folded.writer(),
            pool,
            &known,
            &former,
            jiff::Timestamp::now(),
        )
        .await
        .expect("the mail family activates");
        let mail = std::sync::Arc::new(
            jojobot_domain::log::mail::Mail::over_log(
                folded.writer().family_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(folded.writer().serial()),
        );
        TestStore {
            folded,
            store,
            reads,
            writes,
            mail,
        }
    }

    /// The fold by value, for a case that hands it on or wraps it itself. The fold
    /// is the only holder of its own `Arc`, so this takes it back out.
    pub fn into_folded(self) -> crate::fold::Folded {
        std::sync::Arc::try_unwrap(self.folded)
            .unwrap_or_else(|_| panic!("nothing else holds the fold of a fresh store"))
    }
}

impl std::ops::Deref for TestStore {
    type Target = crate::fold::Folded;
    fn deref(&self) -> &crate::fold::Folded {
        &self.folded
    }
}

async fn import_claims(
    pool: &sqlx::MySqlPool,
    supplied: &jojobot_domain::memory::owned::Provisions,
) {
    try_import_claims(pool, supplied)
        .await
        .expect("the claims import runs");
    let _ = settle_supply(pool, supplied).await;
}

/// **What the boot does after the import**: the State holds the declarations of the
/// kinds the build ships and the supply list the build holds.
async fn settle_supply(
    pool: &sqlx::MySqlPool,
    supplied: &jojobot_domain::memory::owned::Provisions,
) -> usize {
    // The boot then makes the State hold the declarations of the kinds it ships.
    // The declarations come from the build's own list, as the boot's reconcile takes
    // them: a kind that names no keys declares nothing but its object.
    let all = jojobot_domain::memory::kinds::shipped_declarations();
    let names: Vec<String> = all
        .iter()
        .map(|declaration| declaration.name.clone())
        .collect();
    let shipped: Vec<_> = all
        .into_iter()
        .filter(|declaration| !declaration.fields.is_empty())
        .collect();
    let now = jiff::Timestamp::now();
    // The seam is what the reconcile plans over and commits through.
    let writer = crate::writer::Writer::default();
    open_seam(&writer, pool).await;
    crate::claims_import::declare_the_kinds_once(&writer, pool, now)
        .await
        .expect("the shipped kinds reach the State");
    crate::claims_import::reconcile_supply_list_once(
        &writer,
        pool,
        supplied,
        &shipped,
        &names,
        now,
        now.to_zoned(jiff::tz::TimeZone::UTC).date(),
    )
    .await
    .expect("the shipped declarations reach the State");
    shipped.len()
}

/// **The directory that holds this process's template, and no other
/// process's.** Named for the process, so two runs on one machine never share
/// one and a migration added between runs cannot meet a stale template.
const TEMPLATE_DIR_PREFIX: &str = "jojobot-store-template-";

/// The same, for the store this process shares ([`shared_database`]).
const SHARED_DIR_PREFIX: &str = "jojobot-store-shared-";

/// Build the template once for this process: migrate one database on a store of
/// its own and back it up to a directory a running server can restore from.
///
/// **A backup and not a copy of the data directory.** A running server cannot
/// clone a live database directory, because it holds a chunk journal, and a
/// directory copy is only seen by a server that starts after it. A backup
/// restores into a server that is already up.
async fn build_template() -> Result<std::path::PathBuf, crate::dolt::StartError> {
    let root = std::env::temp_dir().join(format!("{TEMPLATE_DIR_PREFIX}{}", std::process::id()));
    sweep_dead_templates();
    match build_template_in(&root).await {
        Ok(backup) => {
            remove_template_at_exit(root);
            Ok(backup)
        }
        // A build that failed leaves a half-made directory nobody will use.
        Err(e) => {
            let _ = std::fs::remove_dir_all(&root);
            Err(e)
        }
    }
}

async fn build_template_in(
    root: &std::path::Path,
) -> Result<std::path::PathBuf, crate::dolt::StartError> {
    use crate::dolt::StartError;
    let backup = root.join("backup");
    let building = root.join("building");
    std::fs::create_dir_all(&building).map_err(|e| StartError::DataDir {
        path: building.clone(),
        why: e.to_string(),
    })?;
    let mut store = start_unhurried(&building, free_port()).await?;
    let pool = store.database("template").await?;
    crate::dolt::migrate::run(&pool)
        .await
        .map_err(|e| StartError::Spawn(e.to_string()))?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CALL DOLT_BACKUP('sync-url', 'file://{}')",
        backup.display()
    )))
    .execute(&pool)
    .await
    .map_err(|e| StartError::Spawn(e.to_string()))?;
    pool.close().await;
    store.stop().await;
    let _ = std::fs::remove_dir_all(&building);
    Ok(backup)
}

/// **The template lives as long as this process does, and goes when it exits.**
/// Every case restores from it, so no case can own it, and a static is never
/// dropped; the hook below runs on the way out of a normal end and of a failed
/// run alike. A kill does not reach it, which is what the sweep is for.
fn remove_template_at_exit(root: std::path::PathBuf) {
    static ROOTS: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    extern "C" fn at_exit() {
        if let Ok(mut roots) = ROOTS.lock() {
            for root in roots.drain(..) {
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }
    let first = ROOTS.lock().is_ok_and(|mut held| {
        held.push(root);
        held.len() == 1
    });
    if !first {
        return;
    }
    // SAFETY: the hook takes no arguments and touches only the path above and
    // the file system.
    unsafe {
        libc::atexit(at_exit);
    }
}

/// Remove the templates of processes that are gone. A process cannot clean up
/// after a kill, so the next one to build a template does it.
///
/// **Only a process that is certainly gone counts.** A process is gone when
/// its entry under `/proc` is, and when `/proc` itself cannot be read nothing is
/// known, so nothing is removed.
fn sweep_dead_templates() {
    sweep_dead_templates_in(&std::env::temp_dir());
}

fn sweep_dead_templates_in(parent: &std::path::Path) {
    if !std::path::Path::new("/proc/self").exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(pid) = [TEMPLATE_DIR_PREFIX, SHARED_DIR_PREFIX]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        if !std::path::Path::new("/proc").join(pid.to_string()).exists() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// **How many lines of a server's stderr a failed boot quotes.**
pub const STDERR_TAIL_LINES: usize = 20;

/// **A boot that never printed its serving line**, with what to read it by: how
/// long it was waited for, what it printed on stdout, how its process ended and the
/// last lines of its stderr. A red run with this in it names a broken build or a
/// process killed from outside, which a bare "never served" cannot tell apart.
#[derive(Debug)]
pub struct BootFailure {
    /// How long the boot was waited for.
    pub after: std::time::Duration,
    /// What the process printed on stdout before it stopped.
    pub stdout: Vec<String>,
    /// How the process ended: the signal that killed it, its exit status, or that
    /// it was still running and was killed when the wait ended.
    pub ended: String,
    /// The last [`STDERR_TAIL_LINES`] lines of its stderr, oldest first.
    pub stderr_tail: Vec<String>,
}

impl std::fmt::Display for BootFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "never reached its serving line after {:?}; the process {}; stdout:\n{}\nstderr ended: {}",
            self.after,
            self.ended,
            self.stdout.join("\n"),
            self.stderr_tail.join(" | ")
        )
    }
}

/// **A boot that reached its serving line**, and the pipes to keep reading: a pipe
/// nobody reads fills, after which the process blocks inside a write.
pub struct Serving {
    /// The rest of stdout, to be read until the process stops.
    pub stdout: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    /// What stdout printed up to and including the serving line.
    pub seen: Vec<String>,
}

/// **The port a serving line names**, from `serving http://127.0.0.1:PORT/mcp`.
/// A caller that starts the binary on port 0 learns its port here.
pub fn served_port(line: &str) -> Option<u16> {
    let (address, _) = line.split("serving http://").nth(1)?.split_once("/mcp")?;
    address.rsplit(':').next()?.parse().ok()
}

impl Serving {
    /// **The port the binary reports it serves on**, read from the serving line.
    pub fn port(&self) -> u16 {
        self.seen
            .last()
            .and_then(|line| served_port(line))
            .expect("the serving line names a port")
    }
}

/// **Wait for a child to print `serving`, or say how it failed.** The child is
/// spawned with stdout piped, and stderr piped when its words are wanted; stderr
/// is read as it arrives and its last [`STDERR_TAIL_LINES`] lines are kept, and
/// go on being read after a good boot so the pipe never fills. A boot that fails
/// is waited on, and the failure names the signal that killed the process or the
/// status it exited with, not only that its stdout closed.
pub async fn wait_for_serving_line(
    child: &mut tokio::process::Child,
    within: std::time::Duration,
    serving: &str,
) -> Result<Serving, BootFailure> {
    use tokio::io::AsyncBufReadExt;
    let tail = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    let reading_stderr = child.stderr.take().map(|stderr| {
        let keeping = tail.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut kept = keeping.lock().expect("the stderr tail");
                if kept.len() == STDERR_TAIL_LINES {
                    kept.pop_front();
                }
                kept.push_back(line);
            }
        })
    });
    let stdout = child.stdout.take().expect("stdout was piped");
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut seen = Vec::new();
    let began = std::time::Instant::now();
    let served = tokio::time::timeout(within, async {
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    let hit = line.contains(serving);
                    seen.push(line);
                    if hit {
                        return true;
                    }
                }
                Ok(None) | Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    if served {
        return Ok(Serving {
            stdout: lines,
            seen,
        });
    }
    use std::os::unix::process::ExitStatusExt;
    let ended = match tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await {
        Ok(Ok(status)) => match status.signal() {
            Some(signal) => format!("was killed by signal {signal}"),
            None => format!(
                "exited with status {}",
                status
                    .code()
                    .map_or("unknown".to_string(), |c| c.to_string())
            ),
        },
        Ok(Err(e)) => format!("could not be waited on: {e}"),
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            "was still running when the wait ended, and was killed".to_string()
        }
    };
    if let Some(reading) = reading_stderr {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), reading).await;
    }
    let stderr_tail = tail
        .lock()
        .expect("the stderr tail")
        .iter()
        .cloned()
        .collect();
    Err(BootFailure {
        after: began.elapsed(),
        stdout: seen,
        ended,
        stderr_tail,
    })
}

/// **Every ledger event the store's log holds, oldest first.** A case that asked
/// the old tables how many ids were spent asks this instead: the ledger lives in
/// the log, and the old tables are no longer written.
pub async fn ledger_events(
    pool: &sqlx::MySqlPool,
) -> Vec<jojobot_domain::request::events::LedgerEvent> {
    crate::ledger_log::read_events(pool)
        .await
        .expect("the log is readable")
}

/// **Append one ledger event to the log as the ledger's own writer would**, in a
/// batch of its own. `name` makes the batch's id, so one database can hold several.
/// The answer is the position the event took.
pub async fn plant_ledger_event(
    pool: &sqlx::MySqlPool,
    name: &str,
    event: &jojobot_domain::request::events::LedgerEvent,
) -> u64 {
    plant_member(pool, name, crate::ledger_log::codec::encode(event)).await
}

/// **Append one live receipt to the ledger through the log's own write path**: a
/// committed request of the bot `actor` (its badge) under the id `id`, kept for the
/// whole window from now. The answer is the value a lookup of it must return.
pub async fn plant_a_live_receipt(
    pool: &sqlx::MySqlPool,
    actor: &str,
    id: &str,
) -> jojobot_domain::request::Stored {
    use jojobot_domain::log::{ObjectId, RequestId};
    use jojobot_domain::request::events::{Commit, LedgerEvent, Request, RequestKey};
    let now = jiff::Timestamp::now();
    let commit = Commit {
        request: Request {
            key: RequestKey {
                actor: ObjectId(actor.into()),
                id: RequestId(id.into()),
                generation: 1,
            },
            verb: "capture".into(),
            digest: "digest-live-receipt".into(),
        },
        landed: "{\"live\":\"landed\"}".into(),
        receipt: Some("{\"live\":\"receipt\"}".into()),
        written_at: now,
        expires_at: now + jojobot_domain::request::KEPT_FOR,
    };
    plant_ledger_event(
        pool,
        &format!("receipt-{id}"),
        &LedgerEvent::RequestCommitted(commit.clone()),
    )
    .await;
    jojobot_domain::request::Stored {
        verb: commit.request.verb,
        digest: commit.request.digest,
        landed: commit.landed,
        receipt: commit.receipt,
    }
}

/// **Append a member of another family behind whatever the log holds**, as that
/// family's writer would: one teaching event in a batch of its own. A case that
/// wants the ledger's replay to cross a member it does not read calls this. `name`
/// makes the batch's id, so one database can hold several planted members. The
/// answer is the position the member took.
pub async fn plant_foreign_member(pool: &sqlx::MySqlPool, name: &str) -> u64 {
    use jojobot_domain::teaching::events::{RunId, TeachingEvent};
    let member = crate::teaching_log::codec::encode(&TeachingEvent::Cleared {
        run: RunId("homer".into()),
    });
    plant_member(pool, name, member).await
}

/// **Append a member of the ledger's own family whose kind this build does not
/// know**, as a later build would have written it. The ledger's replay refuses a
/// log that holds one. The answer is the position the member took.
pub async fn plant_unknown_ledger_member(pool: &sqlx::MySqlPool, name: &str) -> u64 {
    let member = serde_json::to_vec(&jojobot_domain::log::Event {
        event_kind: "LedgerSomethingNew".to_string(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: None,
        imported_source_time: None,
        payload: serde_json::json!({}),
    })
    .expect("an envelope");
    plant_member(pool, name, member).await
}

async fn plant_member(pool: &sqlx::MySqlPool, name: &str, member: Vec<u8>) -> u64 {
    use jojobot_domain::log::{BatchId, Position, SealedBatch};
    let log = crate::dolt_log::DoltLog::open(pool.clone())
        .await
        .expect("the log opens");
    let mut tx = pool.begin().await.expect("a transaction");
    let head = log.head_in(&mut tx).await.expect("the head");
    let batch = SealedBatch::seal(
        BatchId(format!("foreign:{name}")),
        Position(head),
        jiff::Timestamp::now(),
        1,
        vec![member],
    )
    .expect("a batch");
    let staged = log
        .stage(&mut tx, Position(head), &batch)
        .await
        .expect("the batch is staged");
    tx.commit().await.expect("the batch commits");
    staged.committed();
    batch.range().first.0
}

/// **The id of one stored batch, whichever form its row is in.**
pub fn stored_batch_id(payload: &[u8]) -> String {
    crate::dolt_log::DoltLog::decode_stored(payload)
        .expect("a stored batch")
        .header()
        .batch_id
        .0
        .clone()
}

/// **The members of one stored batch, whichever form its row is in.**
pub fn stored_members(payload: &[u8]) -> Vec<Vec<u8>> {
    crate::dolt_log::DoltLog::decode_stored(payload)
        .expect("a stored batch")
        .members()
        .to_vec()
}

/// The import detector's page size, for fixtures that must lie beyond it.
pub fn claims_import_page_size() -> usize {
    crate::ledger_log::READ_BOUND
}

/// **Every claims event the store's log holds, oldest first.** A case that wants
/// to know what the claims import wrote reads the log with this.
pub async fn claims_events(
    pool: &sqlx::MySqlPool,
) -> Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>> {
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the log is readable");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in stored_members(&payload) {
            if let Some(event) =
                crate::claims_log::codec::decode_own(&bytes).expect("a claims event reads")
            {
                events.push(event);
            }
        }
    }
    events
}

/// Append a claims event past the guards to exercise reads of stored damage.
pub async fn plant_claim_event(
    pool: &sqlx::MySqlPool,
    name: &str,
    event: &jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>,
) -> u64 {
    plant_member(pool, name, crate::claims_log::codec::encode(event)).await
}

/// **Take the receipt fills out of the log, as a stop between a write's commit
/// and the store of its receipt leaves it.** Returns how many batches went. Only
/// a batch that holds nothing but receipt fills is removed.
pub async fn drop_receipt_fills(pool: &sqlx::MySqlPool) -> u64 {
    use jojobot_domain::request::events::LedgerEvent;
    let rows: Vec<(String, Vec<u8>)> =
        sqlx::query_as("SELECT slot, payload FROM event_log WHERE first_position IS NOT NULL")
            .fetch_all(pool)
            .await
            .expect("the log is readable");
    let mut dropped = 0;
    for (slot, payload) in rows {
        let only_fills = stored_members(&payload).iter().all(|bytes| {
            matches!(
                crate::ledger_log::codec::decode_own(bytes).expect("a member reads"),
                Some(LedgerEvent::RequestReceiptRecorded { .. })
            )
        });
        if only_fills {
            sqlx::query("DELETE FROM event_log WHERE slot = ?")
                .bind(slot)
                .execute(pool)
                .await
                .expect("the batch goes");
            dropped += 1;
        }
    }
    dropped
}

/// **The statements of a dump, split at the semicolons that end one.** A `CREATE
/// TABLE` spans many lines, so the dump is read as a stream rather than by line.
/// A semicolon inside a single-quoted value ends nothing: the reader follows the
/// quotes, a backslash that escapes the next character and a doubled quote.
pub fn split_sql_statements(dump: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut in_value = false;
    let mut chars = dump.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        if in_value {
            match c {
                '\\' => current.extend(chars.next()),
                '\'' if chars.peek() == Some(&'\'') => current.extend(chars.next()),
                '\'' => in_value = false,
                _ => {}
            }
        } else if c == '\'' {
            in_value = true;
        } else if c == ';' {
            statements.push(std::mem::take(&mut current).trim().to_string());
        }
    }
    let rest = current.trim();
    if !rest.is_empty() {
        statements.push(format!("{rest};"));
    }
    statements.retain(|statement| statement != ";");
    statements
}

/// **The helpers of a case whose subject is the rows themselves**: it plants the
/// shapes a store from an earlier build holds, and the claims import reads them.
/// A case that is not about the rows opens a [`TestStore`], which begins a fresh log.
/// These go with the importer.
pub mod legacy {
    /// The declaration keys an older release left in `type_field`, before import.
    /// Kind objects are seeded separately in the log after that import.
    pub async fn seed_declaration_rows(
        pool: &sqlx::MySqlPool,
        token: &str,
        origin: jojobot_domain::memory::types::Origin,
        keys: &[jojobot_domain::memory::types::Field],
    ) -> Result<(), sqlx::Error> {
        for (ordinal, field) in keys.iter().enumerate() {
            sqlx::query(
                "INSERT INTO type_field (type_name, key_name, ordinal, holds, folds, origin, owner, required, one_of)
                 VALUES (?, ?, ?, ?, ?, ?, 'kind', ?, ?)",
            )
            .bind(token)
            .bind(&field.key)
            .bind(ordinal as i64 + 1)
            .bind(field.holds_token())
            .bind(field.folds.as_token())
            .bind(origin.as_token())
            .bind(field.required)
            .bind(field.one_of_cell())
            .execute(pool)
            .await?;
        }
        Ok(())
    }

    /// Put the kind object a preceding release already wrote into the log.
    pub async fn seed_kind_in_log(
        pool: &sqlx::MySqlPool,
        token: &str,
        origin: jojobot_domain::memory::types::Origin,
    ) -> Result<(), String> {
        let writer = crate::writer::Writer::default();
        super::open_seam(&writer, pool).await;
        let seam = writer.seam().ok_or("the seam is missing")?;
        let events = seam.read_claims(|state| {
            if state.kind_objects().next().is_none() {
                match origin {
                    jojobot_domain::memory::types::Origin::Shipped => {
                        jojobot_domain::log::claims::import::reconcile_kinds(state, &[token], &[])
                    }
                    jojobot_domain::memory::types::Origin::Declared => {
                        jojobot_domain::log::claims::import::reconcile_kinds(
                            state,
                            &[],
                            &[(token.to_string(), origin)],
                        )
                    }
                }
            } else {
                jojobot_domain::log::claims::import::kind_object_events(state, token, Some(origin))
            }
        });
        if !events.is_empty() {
            writer
                .run(async move {
                    seam.submit(Vec::new(), events, jiff::Timestamp::now())
                        .await
                })
                .await
                .map_err(|e| e.to_string())?;
        }
        writer.drain().await;
        Ok(())
    }

    /// Seed the legacy rows an importing or repairing boot reads, without emitting
    /// claims events. Call before opening a writer over this database.
    pub async fn seed_entity_rows(
        pool: &sqlx::MySqlPool,
        new: jojobot_domain::memory::NewEntity,
    ) -> Result<jojobot_domain::memory::Entity, sqlx::Error> {
        use jojobot_domain::memory::Entity;
        let mut tx = pool.begin().await?;
        let badge = jojobot_domain::handle::draw(6);
        let ordinal: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(ordinal), 0) + 1 FROM entity_write WHERE entity = ?",
        )
        .bind(new.id.as_str())
        .fetch_one(&mut *tx)
        .await?;
        let parent: Option<String> = match &new.parent {
            Some(parent) => {
                sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
                    .bind(parent.as_str())
                    .fetch_one(&mut *tx)
                    .await?
            }
            None => None,
        };
        let entity = Entity {
            kind: new.id.kind().expect("a fixture handle has a declared kind"),
            id: new.id,
            name: new.name.trim().to_string(),
            aliases: new.aliases.iter().map(|a| a.trim().to_string()).collect(),
            source: new.source.trim().to_string(),
            crm: new.crm.map(|c| c.trim().to_string()),
            parent: new.parent,
            boot: new.boot,
            badge: Some(badge.clone()),
            archived: None,
            merged_into: None,
            folded_names: Vec::new(),
        };
        sqlx::query("INSERT INTO entity (id, kind, name, source, crm, parent, boot, prose, badge) VALUES (?, ?, ?, ?, ?, ?, ?, '', ?)")
        .bind(entity.id.as_str()).bind(entity.kind.as_token()).bind(&entity.name)
        .bind(&entity.source).bind(&entity.crm).bind(&parent).bind(entity.boot.as_token())
        .bind(&badge).execute(&mut *tx).await?;
        for (ordinal, alias) in entity.aliases.iter().enumerate() {
            sqlx::query("INSERT INTO entity_alias (entity, ordinal, alias) VALUES (?, ?, ?)")
                .bind(&badge)
                .bind(ordinal as i64 + 1)
                .bind(alias)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge, session) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '', ?, ?)")
        .bind(entity.id.as_str()).bind(ordinal).bind(jiff::Timestamp::now().to_string())
        .bind(entity.kind.as_token()).bind(&entity.name).bind(&entity.source).bind(&entity.crm)
        .bind(&parent).bind(entity.boot.as_token())
        .bind(serde_json::to_string(&entity.aliases).expect("aliases are JSON"))
        .bind(&badge).bind(new.session).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(entity)
    }

    /// The claims import for a database that holds rows: the importer runs.
    pub async fn import_claims_now(pool: &sqlx::MySqlPool) {
        import_claims_supplying(pool, &jojobot_domain::memory::owned::Provisions::default()).await;
    }

    /// The claims import with the build's supplied records, as the boot runs it, for a
    /// database that holds rows.
    pub async fn import_claims_supplying(
        pool: &sqlx::MySqlPool,
        supplied: &jojobot_domain::memory::owned::Provisions,
    ) {
        super::legacy_import_tables(pool)
            .await
            .expect("the recorded legacy tables");
        super::import_claims(pool, supplied).await;
        // The boot then declares the shipped kinds in the State, so a handle is
        // judged against the kinds the State holds.
        super::settle_supply(pool, supplied).await;
    }

    /// A writer over a database that holds rows: the claims are imported now, and the
    /// fold answers a write through the writer that holds them.
    pub async fn writer_over(pool: &sqlx::MySqlPool) -> crate::fold::Folded {
        writer_over_store(
            pool,
            std::sync::Arc::new(crate::dolt::memory::DoltMemory::open(pool.clone()).journaled()),
        )
        .await
    }

    /// The same writer, over a journaled store the case holds too.
    pub async fn writer_over_store(
        pool: &sqlx::MySqlPool,
        store: std::sync::Arc<crate::dolt::memory::DoltMemory>,
    ) -> crate::fold::Folded {
        import_claims_supplying(pool, &jojobot_domain::memory::owned::Provisions::default()).await;
        let folded = crate::fold::Folded::new(store);
        // The boot opens the ledgers before it fills the fold, so the verbs of `Writes`
        // commit through this writer and the reads answer from the State it holds.
        super::open_seam(&folded.writer(), pool).await;
        folded.rebuild().await.expect("the image fills");
        folded
    }

    /// A writer over a store that knows the supplied records, for a database that holds rows.
    pub async fn writer_over_knowing(
        pool: &sqlx::MySqlPool,
        supplied: jojobot_domain::memory::owned::Provisions,
    ) -> (
        crate::fold::Folded,
        std::sync::Arc<crate::dolt::memory::DoltMemory>,
    ) {
        import_claims_supplying(pool, &supplied).await;
        let store = std::sync::Arc::new(
            crate::dolt::memory::DoltMemory::open(pool.clone())
                .journaled()
                .knowing(supplied),
        );
        let folded = crate::fold::Folded::new(store.clone());
        // The boot opens the ledgers before it fills the fold; the State answers from
        // them, and the supplied records are in it.
        folded
            .writer()
            .open_ledgers(pool)
            .await
            .expect("the ledgers open");
        folded.rebuild().await.expect("the image fills");
        (folded, store)
    }

    /// A store a case writes through, over a database that holds rows: the kinds are
    /// seeded and the claims import runs first. Answers the fold and the store under it.
    pub async fn through_a_writer(
        pool: &sqlx::MySqlPool,
    ) -> (crate::fold::Folded, crate::dolt::memory::DoltMemory) {
        import_claims_supplying(pool, &jojobot_domain::memory::owned::Provisions::default()).await;
        let store = crate::dolt::memory::DoltMemory::open(pool.clone()).journaled();
        let folded = crate::fold::Folded::new(std::sync::Arc::new(store.clone()));
        super::open_seam(&folded.writer(), pool).await;
        folded.rebuild().await.expect("the image fills");
        (folded, store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    /// **A template of a process that is gone is removed, and one of a live
    /// process is kept.** The dead one is a process this case started and
    /// waited for, so its number is certainly free; the live one is this
    /// process. A directory that is not a template's name is left alone.
    #[test]
    fn the_sweep_removes_the_template_of_a_dead_process_and_keeps_a_live_ones() {
        let parent = Scratch::new("template-sweep");
        let mut child = std::process::Command::new("true")
            .spawn()
            .expect("a child to start");
        let dead = child.id();
        child.wait().expect("the child ends");
        let template = |pid: u32| parent.0.join(format!("{TEMPLATE_DIR_PREFIX}{pid}"));
        let gone = template(dead);
        let live = template(std::process::id());
        let other = parent.0.join("jojobot-store-template-not-a-pid");
        for dir in [&gone, &live, &other] {
            std::fs::create_dir_all(dir.join("backup")).expect("a template");
        }
        sweep_dead_templates_in(&parent.0);
        assert!(!gone.exists(), "the template of a dead process was kept");
        assert!(live.is_dir(), "the template of a live process was removed");
        assert!(other.is_dir(), "a name that is no template's was removed");
    }

    /// **A port the suites are handed is claimed in the arbiter every harness
    /// shares**, so a room can never be offered it. The claim is read through
    /// the arbiter's own public door and not through anything this file
    /// holds: a port from a private scheme would come back claimable.
    #[test]
    fn a_free_port_is_held_in_the_arbiter_the_rooms_draw_from() {
        let port = free_port();
        assert!(
            jojobot_ports::try_claim(port)
                .expect("the claim can be tried")
                .is_none(),
            "a port from free_port() was free for another harness to claim",
        );
    }

    /// **Two stores start at the same moment, each on a port of its own, and
    /// both come up.**
    ///
    /// The real thing rather than a model of it: two servers, started
    /// concurrently on two claimed ports, each binding its own for real. This
    /// is the failure as it arrives in a run — `PortTaken`, on a suite that
    /// changed nothing — and it is the one a helper that only narrows the
    /// window still produces.
    ///
    /// **How fast a pool hands out a connection is not what this asserts**, so
    /// the case gives each start a window as long as the one a store has to
    /// answer in. The window `start` itself passes is a probe's, a fifth of a
    /// second, and a machine running several bars at once can take longer than
    /// that to open a connection without anything being wrong with the ports.
    #[tokio::test]
    async fn two_stores_started_together_both_take_a_port() {
        let scratch = Scratch::new("port-block-together");
        let here_port = free_port();
        let there_port = free_port();
        assert_ne!(
            here_port, there_port,
            "the arbiter handed one port to two claimers"
        );

        let here = scratch.0.join("one");
        let there = scratch.0.join("other");
        let (first, second) = tokio::join!(
            start_unhurried(&here, here_port),
            start_unhurried(&there, there_port),
        );

        let mut first = first.expect("the first store comes up");
        let mut second = second.expect("the second store comes up, on a port of its own");
        first.stop().await;
        second.stop().await;
    }

    /// **A process can hold a whole run's cumulative total, not just a handful
    /// of concurrent servers.**
    ///
    /// `free_port` claims a port for the life of the process, and every
    /// `#[tokio::test]` of a suite that spawns its own store draws one. The
    /// busiest lib draws about a hundred in one run, and the busiest room suite
    /// about two hundred over the rooms' own use of the same arbiter. A hundred
    /// distinct ports from one process is the figure this pins: a draw that
    /// repeated a port, or ran out early, would fail a test that changed
    /// nothing.
    #[test]
    fn a_process_is_handed_a_hundred_distinct_ports_in_one_run() {
        let handed: Vec<u16> = (0..100).map(|_| free_port()).collect();

        let mut unique = handed.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            100,
            "a hundred calls must hand out a hundred distinct ports: {handed:?}",
        );
    }

    /// **How many rows each table of the current database holds**, by table.
    async fn row_counts(pool: &sqlx::MySqlPool) -> Vec<(String, i64)> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = DATABASE() ORDER BY table_name",
        )
        .fetch_all(pool)
        .await
        .expect("tables readable");
        let mut counts = Vec::new();
        for table in tables {
            let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM `{table}`"
            )))
            .fetch_one(pool)
            .await
            .expect("rows countable");
            counts.push((table, n));
        }
        counts
    }

    /// 🚨 **The assertion a templated database rests on.** A database restored
    /// from the template must read the same as one migrated fresh: the same
    /// schema (every table, column, type, nullability and index), the same
    /// migration ledger, nothing left for `migrate::run` to apply, and, once
    /// the kinds are seeded in both, the same rows in every table.
    ///
    /// **Both halves.** The fresh database is the oracle the templated one is
    /// held to, and the ledger is read as a list that must be non-empty, so a
    /// comparison of two empty databases cannot pass. A template that lacks
    /// the last migration fails the schema, the ledger and the no-op run at
    /// once.
    #[tokio::test]
    async fn a_templated_database_reads_the_same_as_a_freshly_migrated_one() {
        use crate::dolt::migrate;
        use crate::dolt::migrate::tests::schema_fingerprint;

        let scratch = Scratch::new("templated-canary");
        let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
            .await
            .expect("the store comes up");
        let fresh = store
            .database("fresh")
            .await
            .expect("a database of its own");
        migrate::run(&fresh).await.expect("the schema");
        let templated = migrated_database(&store, "templated")
            .await
            .expect("a templated database");

        assert_eq!(
            schema_fingerprint(&fresh).await,
            schema_fingerprint(&templated).await,
            "a templated database must carry the schema a fresh migration builds"
        );

        let ledger = |pool: sqlx::MySqlPool| async move {
            sqlx::query_scalar::<_, String>("SELECT version FROM schema_migration ORDER BY version")
                .fetch_all(&pool)
                .await
                .expect("the ledger is readable")
        };
        let fresh_ledger = ledger(fresh.clone()).await;
        assert_eq!(fresh_ledger, ["0132_kind_leaves", "baseline-1"]);
        assert_eq!(
            fresh_ledger,
            ledger(templated.clone()).await,
            "a templated database must carry the ledger a fresh migration writes"
        );
        assert_eq!(
            migrate::run(&templated).await.expect("the schema"),
            Vec::<String>::new(),
            "nothing is left to apply on a templated database"
        );

        let seeded = row_counts(&fresh).await;
        assert!(
            seeded.iter().any(|(_, n)| *n > 0),
            "seeding the kinds must leave rows, or this compares empty tables: {seeded:?}"
        );
        assert_eq!(
            seeded,
            row_counts(&templated).await,
            "a seeded templated database must hold the rows a seeded fresh one holds"
        );
        store.stop().await;
    }

    /// **Two calls with one name get two paths, however many run at once.** A
    /// path named for the process alone is the same path for every test in it.
    /// The calls are made from many threads together, as the tests of one binary
    /// are, and the count of distinct paths must be the count of calls.
    #[test]
    fn a_scratch_name_asked_for_by_many_tests_at_once_is_given_a_path_each() {
        let asked = 64;
        let paths: std::collections::BTreeSet<std::path::PathBuf> = (0..asked)
            .map(|_| std::thread::spawn(|| scratch_path("jojobot-scratch-case")))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|thread| thread.join().expect("a call returns"))
            .collect();
        assert_eq!(paths.len(), asked, "two calls were given one path");
        assert!(
            paths.iter().all(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .and_then(jojobot_ports::scratch::owner)
                    == Some(std::process::id())
            }),
            "the shared sweep can identify every scratch owner: {paths:?}"
        );
        assert!(
            paths
                .iter()
                .all(|path| path.starts_with(std::env::temp_dir())),
            "a path is made under the temp directory: {paths:?}"
        );
    }

    async fn probe_rows(pool: &sqlx::MySqlPool) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(*) FROM isolation_probe")
            .fetch_one(pool)
            .await
    }

    /// **Two cases on the shared store cannot see each other's data.** A table
    /// made and filled in one database is absent from a second one opened after
    /// the write.
    #[tokio::test]
    async fn a_row_written_in_one_shared_database_is_not_in_another() {
        // **One label for both**, so only the counter tells the two names apart.
        let writer = shared_database("isolation").await.expect("one");
        sqlx::query("CREATE TABLE isolation_probe (n INT)")
            .execute(&writer)
            .await
            .expect("a table is made");
        sqlx::query("INSERT INTO isolation_probe VALUES (1)")
            .execute(&writer)
            .await
            .expect("a row is written");
        assert_eq!(probe_rows(&writer).await.expect("the writer reads it"), 1);
        let reader = shared_database("isolation").await.expect("two");
        assert!(
            probe_rows(&reader).await.is_err(),
            "the second database has no such table"
        );
    }

    /// **Every case on the shared store reaches one server**, so the server is
    /// started once per binary and not once per case.
    #[tokio::test]
    async fn two_cases_on_the_shared_store_reach_one_server() {
        let port = |pool: sqlx::MySqlPool| async move {
            sqlx::query_scalar::<_, i64>("SELECT @@port")
                .fetch_one(&pool)
                .await
                .expect("the server names its port")
        };
        let one = shared_database("isolation_port_a").await.expect("one");
        let two = shared_database("isolation_port_b").await.expect("two");
        assert_eq!(port(one).await, port(two).await);
    }
}

#[cfg(test)]
mod kind_ports;
#[cfg(test)]
mod kind_schema_ports;
#[cfg(test)]
mod log_cancel_twins;
#[cfg(test)]
mod log_fold_twins;
pub mod log_harness;
pub mod log_memory;
pub mod overlay_contract;
#[cfg(test)]
mod stored_describing_ports;
#[cfg(test)]
mod supplied_ports;
