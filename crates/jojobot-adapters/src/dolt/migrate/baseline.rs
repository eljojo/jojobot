//! **The baseline: one schema that stands in for the ladder before it.**
//!
//! A store that starts empty applies the baseline, not every migration the
//! ladder ever held. A store the ladder already built holds every version the
//! baseline covers, so the start records the baseline as covered and applies
//! nothing. History stays in the store (rule 687): no second store is ever
//! live, and nothing here reads production.
//!
//! **The start decides in this order, over the ledger it reads:**
//!
//! 1. The ledger holds the baseline: the covered versions are skipped, and the
//!    migrations after the baseline run as they always did.
//! 2. The ledger holds every covered version: record the baseline, apply none of
//!    it. This is the case of a store the ladder built.
//! 3. The ledger holds some covered versions, or any other: refuse, and name the
//!    release whose binary must run first. A partial ladder is a store this
//!    baseline cannot finish.
//! 4. The ledger is empty and the store holds no table: apply the baseline.
//! 5. The ledger is empty, the store holds tables, and a begun marker names the
//!    baseline: an earlier start died inside it. A store with an empty ledger
//!    holds nothing to lose, so every table is dropped and the baseline is
//!    applied again.
//! 6. The ledger is empty, the store holds tables, and nothing says who made
//!    them: refuse. A table nobody marked is never assumed (see [`super::run`]).

use sqlx::{AssertSqlSafe, MySqlPool};

use super::{MigrateError, fail_as, failure, mark_begun, record};

/// One baseline.
pub(crate) struct Baseline {
    /// The name the ledger records.
    pub(crate) version: &'static str,
    /// The schema the covered versions leave, as statements. It is applied by a
    /// start that finds an empty store, which is one run: a death inside it is
    /// answered by dropping every table and applying it again.
    pub(crate) sql: &'static str,
    /// The versions this baseline replaces.
    pub(crate) covers: &'static [&'static str],
    /// The release whose binary brings a store to the covered ladder.
    pub(crate) run_first: &'static str,
}

/// **Bring the store to the baseline, or refuse.** Returns the versions the
/// runner must pass over because the baseline stands in for them: the covered
/// versions, once the baseline is in the ledger.
pub(super) async fn settle(
    pool: &MySqlPool,
    baseline: &Baseline,
    done: &[String],
    begun: &[String],
) -> Result<&'static [&'static str], MigrateError> {
    let version = baseline.version;
    let held = |name: &str| done.iter().any(|seen| seen == name);
    if held(version) {
        return Ok(baseline.covers);
    }
    let covered = baseline.covers.iter().filter(|name| held(name)).count();
    if !done.is_empty() {
        if covered != baseline.covers.len() {
            return Err(refuse(
                version,
                format!(
                    "the ledger holds only part of the ladder this baseline covers; run release {} first",
                    baseline.run_first
                ),
            ));
        }
        tracing::info!(
            version,
            "the ledger holds every covered version, so the baseline is recorded as covered"
        );
        record(pool, version).await?;
        return Ok(baseline.covers);
    }
    let tables = tables_in(pool, version).await?;
    if !tables.is_empty() {
        if !begun.iter().any(|seen| seen == version) {
            return Err(refuse(
                version,
                "the store holds tables no migration recorded, and nothing says who made them"
                    .to_string(),
            ));
        }
        tracing::warn!(
            version,
            tables = tables.len(),
            "a start died inside the baseline, so the store is emptied and the baseline applied again"
        );
        for table in &tables {
            fail_as(
                sqlx::raw_sql(AssertSqlSafe(format!("DROP TABLE `{table}`")))
                    .execute(pool)
                    .await,
                version,
            )?;
        }
    } else if !begun.iter().any(|seen| seen == version) {
        mark_begun(pool, version).await?;
    }
    if let Err(refused) = sqlx::raw_sql(baseline.sql).execute(pool).await {
        return Err(failure(version, refused));
    }
    record(pool, version).await?;
    tracing::info!(version, "a fresh store started from the baseline");
    Ok(baseline.covers)
}

fn refuse(version: &str, why: String) -> MigrateError {
    tracing::error!(version, why, "the baseline was refused");
    MigrateError::Failed {
        version: version.to_string(),
        why,
    }
}

/// The base tables the store holds, leaving out the two ledger tables and the
/// store's own `dolt_` tables.
async fn tables_in(pool: &MySqlPool, version: &str) -> Result<Vec<String>, MigrateError> {
    fail_as(
        sqlx::query_scalar(
            "SELECT table_name FROM information_schema.tables
             WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
               AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
               AND table_name NOT LIKE 'dolt\\_%'
             ORDER BY table_name",
        )
        .fetch_all(pool)
        .await,
        version,
    )
}
