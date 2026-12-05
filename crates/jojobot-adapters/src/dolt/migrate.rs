//! **Schema migrations** — ordered files the server applies on start.
//!
//! The schema has to be able to move without anybody hand-editing a live
//! database, and a first schema with no way to change it makes the next slice a
//! rewrite. So a change is a new file, files run in order, and the database
//! records which have run.
//!
//! **That is the whole mechanism, and keeping it that way is the point** (rule
//! 106). No DSL, no up/down pairs, no generator: this store speaks MySQL, so a
//! migration is SQL. If this file starts growing a language, it has taken the
//! wrong turn.
//!
//! # One statement per file, and it is not a style rule
//!
//! **This store does not roll back schema changes.** A file holding several
//! statements can fail with the earlier ones committed, leaving a schema that
//! is half a version — and no retry repairs it, because the retry fails on what
//! already landed. One statement per file makes the unit of a migration the
//! unit of atomicity the store actually offers.
//!
//! **Idempotency was the alternative and this store cannot carry it.**
//! `CREATE TABLE IF NOT EXISTS` works; `ALTER TABLE … ADD COLUMN IF NOT EXISTS`
//! is a syntax error here, and a plain `ADD COLUMN` fails on the second run. So
//! idempotency would hold only while every migration is a creation, and break
//! silently on the first one that adds a column.
//!
//! A test enforces the rule, because one that lived in this comment is one the
//! next author breaks.
//!
//! **The files are compiled in rather than read from disk.** A deployed binary
//! that needs a directory beside it is one that fails on the machine where the
//! directory was not copied, and the failure arrives at start-up on a live host
//! rather than at build time.

use sqlx::{MySql, MySqlPool, Transaction};

/// One migration: what it is called, what it does, and what it leaves behind.
pub(crate) struct Migration {
    /// The name the ledger records and a failure reports.
    pub(crate) version: &'static str,
    /// The statement. One of them — see `every_migration_is_a_single_statement`.
    sql: &'static str,
    /// **What the schema looks like once this statement has run**, which is how
    /// a start decides whether an interrupted migration landed.
    ///
    /// It is written here rather than read out of the SQL on purpose: parsing
    /// the statement would be this file growing the language rule 106 keeps out
    /// of it. A migration whose shape none of these answers for reaches no
    /// answer at all, and nothing here will point that out — a test has to.
    leaves: Leaves,
}

/// The state left by a table drop. A later migration adds the probe it needs.
#[derive(Clone, Copy)]
enum Leaves {
    NoTable(&'static str),
}

impl Leaves {
    fn table(self) -> &'static str {
        match self {
            Leaves::NoTable(table) => table,
        }
    }

    async fn reached(self, pool: &MySqlPool) -> Result<bool, MigrateError> {
        match self {
            Leaves::NoTable(table) => Ok(!object_exists(pool, table).await?),
        }
    }
}

/// Every migration, in the order they apply.
///
/// **The order is this list, not the filenames** — a sort is a rule somebody
/// has to know, and a list is one they can read. Adding a migration is a line
/// here and a file beside the others; nothing else.
pub(crate) const MIGRATIONS: &[Migration] = &[Migration {
    version: "0132_kind_leaves",
    sql: include_str!("../../migrations/0132_kind_leaves.sql"),
    leaves: Leaves::NoTable("kind"),
}];

/// **The tables derived from the log**, which no commit holds. The runner names each in
/// `dolt_ignore` before any migration runs, so no mark ever sees one unignored: a mark
/// stages with `DOLT_ADD('-A')`, which skips an ignored table, and a table committed once is
/// no longer protected by the row. The names are the tables the migrations create.
const DERIVED_TABLES: &[&str] = &["log_snapshot"];

/// **Name each derived table in `dolt_ignore` as ignored**, before the table exists, on every
/// start. A rule already there is made ignored, whatever it said: a rule that says the table is
/// not ignored would let a mark commit it.
async fn keep_derived_tables_out_of_commits(pool: &MySqlPool) -> Result<(), MigrateError> {
    for table in DERIVED_TABLES {
        fail_as(
            sqlx::query(
                "INSERT INTO dolt_ignore VALUES (?, true) ON DUPLICATE KEY UPDATE ignored = true",
            )
            .bind(*table)
            .execute(pool)
            .await,
            "dolt_ignore",
        )?;
    }
    Ok(())
}

/// The table recording what has run. Created by hand rather than by a
/// migration, because it is what says whether a migration has run.
const LEDGER: &str = "CREATE TABLE IF NOT EXISTS schema_migration (
        version    VARCHAR(64) NOT NULL PRIMARY KEY,
        applied_at VARCHAR(48) NOT NULL
    )";

/// The table recording what has been STARTED. Hand-made beside the ledger,
/// for the reason the ledger is.
///
/// **A row here means the runner issued a migration's statement and did not
/// get to record the outcome.** It is written and committed before the
/// statement goes out, and it is removed whichever way that statement ends —
/// with the ledger row on success, on its own on failure. So a row that
/// outlives a process means one thing only: the run died in the window
/// between the change and the record of it.
///
/// A column on the ledger would have been the obvious home. The ledger is
/// created `IF NOT EXISTS`, so a database that already has one would never
/// gain the column, and `ALTER TABLE ... ADD COLUMN IF NOT EXISTS` is a syntax
/// error on this store — the one shape it cannot make idempotent.
const BEGUN: &str = "CREATE TABLE IF NOT EXISTS schema_migration_begun (
        version VARCHAR(64) NOT NULL PRIMARY KEY
    )";

/// Say that this migration's statement is about to go out, and commit that
/// before it does.
///
/// The order is the whole point: the marker has to be durable BEFORE the
/// change it describes, or the window it exists to describe is still open.
async fn mark_begun(pool: &MySqlPool, version: &str) -> Result<(), MigrateError> {
    fail_as(
        sqlx::query("INSERT INTO schema_migration_begun (version) VALUES (?)")
            .bind(version)
            .execute(pool)
            .await,
        version,
    )?;
    Ok(())
}

/// Why the schema could not be brought to the shape the code expects.
#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    /// A migration failed to apply. Named, because "the schema is wrong" with
    /// no version in it sends an operator reading every file.
    #[error("migration {version} did not apply: {why}")]
    Failed {
        /// Which one.
        version: String,
        /// The store's account. Logged; it does not cross to a caller.
        why: String,
    },
}

/// Bring the database to the schema this build expects.
///
/// Idempotent: a migration already recorded is skipped, so a restart applies
/// nothing.
///
/// # A change and the record of it cannot commit together
///
/// **This store applies a schema change as it goes and ignores the transaction
/// around it.** `BEGIN; CREATE TABLE t; ROLLBACK;` leaves `t` standing;
/// `BEGIN; INSERT; ROLLBACK;` really does discard the row. So DDL and the
/// ledger row that records it are two separate commits, and no arrangement of
/// this code makes them one.
///
/// What is left is a window: the change lands, the process dies, and the
/// ledger never hears about it. **The begun marker is how that window is
/// survived.** It is committed BEFORE the statement goes out and removed
/// however that statement ends — with the ledger row on success, on its own on
/// failure. A marker that outlives a process therefore means one thing: the
/// run died in the window.
///
/// A start that finds one asks the schema whether the change landed. Present,
/// so it did: the version is recorded and the run carries on. Absent, so it
/// did not: the migration is applied normally. Either way the start completes,
/// which is what a boot that could wedge for ever did not do.
///
/// **A migration nobody marked is never assumed.** A table standing there with
/// no marker beside it is indistinguishable from one somebody else put there,
/// and this refuses it rather than adopting it — the marker is what makes
/// acceptance a fact about this runner instead of a guess about the schema.
pub async fn run(pool: &MySqlPool) -> Result<Vec<String>, MigrateError> {
    apply_with(pool, &BASELINE, MIGRATIONS).await
}

/// The recorded 9.3.5 schema, with the imported mail and session tables omitted.
const BASELINE: baseline::Baseline = baseline::Baseline {
    version: "baseline-1",
    sql: include_str!("../../migrations/baseline-1.sql"),
    through: "0131_event_log_batch_checksum",
    run_first: "9.3.5",
};

/// **The versions this build ships, oldest first.** The list the upgrade gate
/// walks, so a migration added to the build is covered by the gate without a case
/// of its own.
pub fn shipped_versions() -> Vec<&'static str> {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .collect()
}

/// **The two ways a start can be interrupted inside one migration.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    /// The marker was committed and the process died before the statement went
    /// out. The change is not in the schema.
    BeforeTheChange,
    /// The marker was committed and the statement landed, and the process died
    /// before the ledger row was written.
    AfterTheChange,
}

/// **Leave `version` interrupted, the way the runner leaves it.** Every earlier
/// migration is applied and recorded by the runner itself, then the runner's own
/// two steps are taken for `version` and the third is not: the marker is
/// committed ([`mark_begun`]), the statement is issued only for
/// [`Interruption::AfterTheChange`], and no ledger row is written. The unit cases
/// of this file and the upgrade gate both build their interrupted stores here, so
/// neither holds a hand-built copy of what an interruption leaves (rule 498).
///
/// A migration an earlier start already recorded is left as it is: the ledger is
/// the runner's, and this adds nothing to it.
pub async fn leave_interrupted(
    pool: &MySqlPool,
    version: &str,
    how: Interruption,
) -> Result<(), MigrateError> {
    leave_interrupted_in(pool, MIGRATIONS, version, how).await
}

/// [`leave_interrupted`] over a list of the caller's own.
async fn leave_interrupted_in(
    pool: &MySqlPool,
    migrations: &[Migration],
    version: &str,
    how: Interruption,
) -> Result<(), MigrateError> {
    let Some(at) = migrations.iter().position(|m| m.version == version) else {
        return Err(MigrateError::Failed {
            version: version.to_string(),
            why: "this build ships no migration of that version".to_string(),
        });
    };
    apply_with(pool, &BASELINE, &migrations[..at]).await?;
    mark_begun(pool, version).await?;
    if how == Interruption::AfterTheChange {
        fail_as(
            sqlx::raw_sql(migrations[at].sql).execute(pool).await,
            version,
        )?;
    }
    Ok(())
}

/// Apply the baseline, then the migrations after it.
async fn apply_with(
    pool: &MySqlPool,
    baseline: &baseline::Baseline,
    migrations: &[Migration],
) -> Result<Vec<String>, MigrateError> {
    fail_as(sqlx::raw_sql(LEDGER).execute(pool).await, "the ledger")?;
    fail_as(sqlx::raw_sql(BEGUN).execute(pool).await, "the ledger")?;
    keep_derived_tables_out_of_commits(pool).await?;

    let done: Vec<String> = fail_as(
        sqlx::query_scalar("SELECT version FROM schema_migration")
            .fetch_all(pool)
            .await,
        "the ledger",
    )?;
    let begun: Vec<String> = fail_as(
        sqlx::query_scalar("SELECT version FROM schema_migration_begun")
            .fetch_all(pool)
            .await,
        "the ledger",
    )?;

    baseline::settle(pool, baseline, &done, &begun).await?;
    let mut applied = Vec::new();
    for migration in migrations {
        let version = migration.version;
        if done.iter().any(|seen| seen == version) {
            continue;
        }
        let interrupted = begun.iter().any(|seen| seen == version);

        // Interrupted, and the change is standing: record it and move on.
        // Nothing is applied here, so nothing joins `applied` — the caller
        // asked what this run changed.
        if interrupted && migration.leaves.reached(pool).await? {
            tracing::info!(
                version,
                object = migration.leaves.table(),
                "an interrupted migration had landed, and the start recorded it"
            );
            record(pool, version).await?;
            continue;
        }

        if matches!(migration.leaves, Leaves::NoTable("kind")) {
            refuse_unlogged_kinds(pool, version).await?;
        }

        // Otherwise it is applied. A marker already there is the interrupted
        // case where the change did NOT land; re-marking it would collide with
        // itself, and it already says what it needs to say.
        if !interrupted {
            mark_begun(pool, version).await?;
        }
        if let Err(refused) = sqlx::raw_sql(migration.sql).execute(pool).await {
            // The store refused it. That is not an interruption, so the marker
            // must not outlive the attempt saying it was one.
            clear_begun(pool, version).await;
            return Err(failure(version, refused));
        }
        record(pool, version).await?;
        applied.push(version.to_string());
    }
    if !applied.is_empty() {
        tracing::info!(?applied, "the store's schema moved");
    }
    Ok(applied)
}

/// Whether the schema holds this table.
///
/// The question a start asks instead of guessing, and the whole of what it
/// asks: the table is there or it is not. Its shape is not inspected, because
/// the marker beside it already says this runner issued the statement that
/// makes it.
async fn object_exists(pool: &MySqlPool, table: &str) -> Result<bool, MigrateError> {
    let found: i64 = fail_as(
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.tables
             WHERE table_schema = DATABASE() AND table_name = ?",
        )
        .bind(table)
        .fetch_one(pool)
        .await,
        table,
    )?;
    Ok(found > 0)
}

/// Record a version as applied and spend its marker, together.
///
/// **These two are one commit and can be**, both being ordinary rows: the
/// transaction this store ignores for schema changes it honours for these. So
/// a version is never recorded with its marker left standing.
async fn record(pool: &MySqlPool, version: &str) -> Result<(), MigrateError> {
    let mut tx: Transaction<'_, MySql> = fail_as(pool.begin().await, version)?;
    fail_as(
        sqlx::query("INSERT INTO schema_migration (version, applied_at) VALUES (?, ?)")
            .bind(version)
            .bind(jiff::Timestamp::now().to_string())
            .execute(&mut *tx)
            .await,
        version,
    )?;
    fail_as(
        sqlx::query("DELETE FROM schema_migration_begun WHERE version = ?")
            .bind(version)
            .execute(&mut *tx)
            .await,
        version,
    )?;
    fail_as(tx.commit().await, version)?;
    Ok(())
}

/// Take the marker back off a migration the store refused.
///
/// **Best effort, and it reports rather than returns.** The caller is already
/// carrying the real failure — the refused migration — and replacing it with
/// the failure to tidy up after it would name the wrong problem. A marker left
/// behind here is the one case that reads as an interruption without being
/// one, so it is logged where an operator will find it.
async fn clear_begun(pool: &MySqlPool, version: &str) {
    if let Err(e) = sqlx::query("DELETE FROM schema_migration_begun WHERE version = ?")
        .bind(version)
        .execute(pool)
        .await
    {
        tracing::error!(
            version,
            error = %e,
            "a refused migration kept its begun marker, so the next start will read it as interrupted"
        );
    }
}

/// Name the migration a failure belongs to, and keep the store's own account
/// in the log rather than in the error a caller might see (rule 53).
fn fail_as<T>(outcome: Result<T, sqlx::Error>, version: &str) -> Result<T, MigrateError> {
    outcome.map_err(|e| failure(version, e))
}

/// The same, for a failure the caller has already taken apart.
/// A caller's kind must survive in the log before its migration source is erased.
async fn refuse_unlogged_kinds(pool: &MySqlPool, version: &str) -> Result<(), MigrateError> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT token FROM kind WHERE origin <> 'shipped' ORDER BY token")
            .fetch_all(pool)
            .await
            .map_err(|e| failure(version, e))?;
    if rows.is_empty() {
        return Ok(());
    }
    jojobot_domain::memory::kinds::intern_declared(rows.iter().cloned());
    let unread = |why: String| MigrateError::Failed {
        version: version.to_string(),
        why,
    };
    let state = crate::claims_log::stored_state(pool)
        .await
        .map_err(unread)?;
    let held: std::collections::HashSet<_> = state.kind_objects().map(|(token, _)| token).collect();
    let missing: Vec<_> = rows
        .iter()
        .filter(|token| !held.contains(token.as_str()))
        .collect();
    if !missing.is_empty() {
        return Err(unread(format!(
            "caller kinds missing from the log: {}; boot release 9.3.5 before dropping the kind table",
            missing
                .into_iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        )));
    }
    Ok(())
}

fn failure(version: &str, e: sqlx::Error) -> MigrateError {
    tracing::error!(version, error = %e, "a migration failed");
    MigrateError::Failed {
        version: version.to_string(),
        why: "the store refused the change".into(),
    }
}

mod baseline;
#[cfg(test)]
mod baseline_tests;
#[cfg(test)]
mod lints;
#[cfg(test)]
pub(crate) mod tests;
