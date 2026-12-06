//! **The boot passes over the claims log.** It begins a fresh log from the
//! supply list of the build, tells whether a log already holds an import, and
//! reconciles the supply list, the shipped declarations and the kinds with the
//! log at every start. Each runs as a job of the writer, so the log head is the
//! one every family shares. A refusal appends nothing: a crash loop is the cost
//! of silent damage in the log.
//!
//! The importer of stored rows lives in the gated [`importer`] module.

use jiff::Timestamp;
use jojobot_domain::log::Position;
use jojobot_domain::log::claims::import::import_completed;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;
use sqlx::MySqlPool;

use crate::claims_log::codec;
use crate::ledger_log::READ_BOUND;
use crate::writer::{Writer, sql};

/// What one call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The log held no claims event, and now holds this many.
    Done {
        events: usize,
        /// What the import of stored rows could not place. Only that import fills it.
        #[cfg(any(test, feature = "testing"))]
        diagnostics: Diagnostics,
    },
    /// The log already held a claims event. Nothing was read or written.
    AlreadyDone,
}

/// Why the import appended nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimsImportError {
    /// The store or the log could not be read or written.
    #[error("the claims import could not reach the store: {0}")]
    Store(String),
    /// The log holds a claims event this build cannot decode: a member of a stored
    /// batch the import or the reconcile reads back. A batch the seam refuses to
    /// stage is [`Self::Refused`], and a failure to reach the log is [`Self::Store`].
    #[error("the log holds a claims event the import cannot read: {0}")]
    Log(String),
    /// The reader found rows it would not place. Each is `table row: what`.
    #[cfg(any(test, feature = "testing"))]
    #[error("the claims import found {count} stored rows it will not guess at: {rows}")]
    Findings { count: usize, rows: String },
    /// The rows do not map to events.
    #[error("the stored rows do not map to claims events: {0}")]
    Unmappable(String),
    /// Admission refused the reconciliation before it reached the log.
    #[error("the claims import refused the batch: {0}")]
    Refused(String),
    /// Whether the batch committed is not known. The next start reads the log.
    #[error("the claims import does not know whether its batch committed")]
    Indeterminate,
}

impl ClaimsImportError {
    /// **Whether starting again can pass.** A failure to reach the store or the log
    /// may be gone on the next start; a row the import will not take, or an event
    /// the build cannot read, fails the same way on every start until a build that
    /// takes it.
    pub fn heals_on_restart(&self) -> bool {
        crate::writer::recovery::StoreError::unknown(self)
    }
}

/// **What a refusal of the seam to stage the import is to the import.** Admission
/// refusing the batch is a row this build will not take: a restart fails the same
/// way until a build that imports it. A failed read or write of the log, a batch
/// whose commit is unknown and another writer's position are failures to reach the
/// store, which a restart may heal. None of them is an event the build cannot read.
fn staging_failed(error: crate::ledger_log::LedgerError) -> ClaimsImportError {
    use crate::ledger_log::LedgerError;
    match error {
        LedgerError::Refused(why) => ClaimsImportError::Refused(why),
        LedgerError::Store(why) => ClaimsImportError::Store(why),
        LedgerError::Indeterminate => ClaimsImportError::Indeterminate,
        LedgerError::Conflict => ClaimsImportError::Store(error.to_string()),
    }
}

impl crate::writer::recovery::StoreError for ClaimsImportError {
    fn store(why: String) -> Self {
        Self::Store(why)
    }
    fn indeterminate() -> Self {
        Self::Indeterminate
    }
    fn unknown(&self) -> bool {
        matches!(self, Self::Store(_) | Self::Indeterminate)
    }
}

fn log_failed(error: jojobot_domain::log::LogError) -> ClaimsImportError {
    ClaimsImportError::Store(error.to_string())
}

/// **Does the log hold a claims event?** The one test of "the import is done",
/// shared by the import and by the boot that picks its write order from it. A
/// member of another family is skipped; one of this family that cannot be read
/// fails the call, because importing over a log this build cannot read would
/// write the rows twice.
async fn log_holds_an_import(writer: &Writer, pool: &sql::Pool) -> Result<bool, ClaimsImportError> {
    let log = writer.shared_log(pool);
    // The head is read on the writer's connection, which takes the one-writer
    // lock first, as the ledger seam's open does.
    let mut tx = pool
        .writer()
        .begin()
        .await
        .map_err(|e| ClaimsImportError::Store(sql::why(&e)))?;
    let settled = log.settle_on(&mut tx).await;
    let _ = tx.rollback().await;
    settled.map_err(log_failed)?;

    let mut from = Position::default();
    loop {
        // Each batch is decoded only when reached, so the first claims event ends the
        // read before any batch after it in the page is decoded.
        let batches = log
            .undecoded_from(from, READ_BOUND)
            .await
            .map_err(log_failed)?;
        let Some(last) = batches.last().map(|batch| batch.last()) else {
            return Ok(false);
        };
        for batch in &batches {
            for member in batch.decode().map_err(log_failed)?.members() {
                if codec::decode_own(member)
                    .map_err(|e| ClaimsImportError::Log(e.to_string()))?
                    .is_some()
                {
                    return Ok(true);
                }
            }
        }
        from = last;
    }
}

/// **Is the claims import already done?** Read before the repair passes run, so
/// the boot knows whether a write of theirs is one the import will take in.
pub async fn claims_import_done(
    writer: &Writer,
    pool: &MySqlPool,
) -> Result<bool, ClaimsImportError> {
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    writer
        .run(async move { log_holds_an_import(&owner, &pool).await })
        .await
}

/// **Does the store hold memory rows?** A thing or a claim in the memory tables. A fresh
/// store holds none; a store a build that kept the memory rows served holds some. Read
/// beside [`claims_import_done`]: rows with no import in the log is a store this line
/// refuses to boot.
pub async fn memory_rows_held(pool: &MySqlPool) -> Result<bool, ClaimsImportError> {
    let held: i64 = sqlx::query_scalar(
        "SELECT (EXISTS(SELECT 1 FROM entity) OR EXISTS(SELECT 1 FROM fact)) + 0",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    Ok(held != 0)
}

/// **The seam stages the import**, under the id it reads as a completed import:
/// until the log holds one, the seam refuses every other claims event. The one
/// stage and commit that the import of rows and the beginning of a fresh log share.
async fn stage_the_import(
    writer: &Writer,
    pool: &sql::Pool,
    events: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
    at: Timestamp,
) -> Result<(), ClaimsImportError> {
    let seam = writer
        .ensure_seam(pool)
        .await
        .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    let mut tx = pool
        .writer()
        .begin()
        .await
        .map_err(|e| ClaimsImportError::Store(sql::why(&e)))?;
    let staged = seam
        .stage_import(&mut tx, events, at)
        .await
        .map_err(staging_failed)?;
    match sql::commit(tx).await {
        Ok(()) => {
            staged.committed();
            Ok(())
        }
        Err(error) => {
            staged.unknown();
            // The error goes through the writer's own classification, which marks
            // the native connection uncertain so the job fences it before the next
            // read of the tail.
            Err(sql::store_error::<ClaimsImportError>(error))
        }
    }
}

/// **Begin a fresh log** for a store that holds no rows to import: the log holds
/// what the import of an empty database holds, the supply identity of each record
/// the build supplies and the event that says the import ran to its end, so the
/// claims State answers from the first read. Appends nothing when the log already
/// holds a claims event. It reads no table and imports nothing.
pub async fn begin_a_fresh_log(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
    refuse_two_records_with_one_first_handle(supplied)?;
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    let supplied = supplied.clone();
    writer
        .run(async move {
            if log_holds_an_import(&owner, &pool).await? {
                return Ok(Imported::AlreadyDone);
            }
            let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();
            let mut events = jojobot_domain::log::claims::supplied::reconcile(
                &jojobot_domain::log::claims::State::default(),
                &supplied,
                day,
            );
            let mapped = events.len();
            events.push(import_completed(mapped));
            stage_the_import(&owner, &pool, events, at).await?;
            Ok(Imported::Done {
                events: mapped,
                #[cfg(any(test, feature = "testing"))]
                diagnostics: Diagnostics::default(),
            })
        })
        .await
}

/// **[`begin_a_fresh_log`] that refuses a store holding a row to import**
/// ([`ClaimsImportError::Unmappable`]): a log begun over such a row would omit it
/// without a word. Legacy shapes use the importer's row reader. A baseline store
/// has no session table for that reader's origin lookup, so its guard asks the
/// retained memory tables whether they hold rows without decoding those rows.
/// Every test store begins its log through this; the serving boot does not.
#[cfg(any(test, feature = "testing"))]
pub async fn begin_a_fresh_log_of_an_empty_store(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
    let session_held: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_name = 'session'",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    let populated = if session_held == 0 {
        let held: i64 = sqlx::query_scalar(
            "SELECT (EXISTS(SELECT 1 FROM entity)
              OR EXISTS(SELECT 1 FROM entity_alias)
              OR EXISTS(SELECT 1 FROM entity_former_handle)
              OR EXISTS(SELECT 1 FROM entity_write)
              OR EXISTS(SELECT 1 FROM fact)
              OR EXISTS(SELECT 1 FROM fact_event_metadata)
              OR EXISTS(SELECT 1 FROM fact_event_ref)
              OR EXISTS(SELECT 1 FROM fact_stands_for)
              OR EXISTS(SELECT 1 FROM fact_write)
              OR EXISTS(SELECT 1 FROM field_link)
              OR EXISTS(SELECT 1 FROM field_write)
              OR EXISTS(SELECT 1 FROM merge_event)
              OR EXISTS(SELECT 1 FROM type_field)
              OR EXISTS(SELECT 1 FROM type_write)) + 0",
        )
        .fetch_one(pool)
        .await
        .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
        held != 0
    } else {
        let read = crate::dolt::memory::DoltMemory::open(pool.clone())
            .knowing(supplied.clone())
            .import_rows()
            .await
            .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
        // The supplied records are rows the reader always finds; nothing else may be there.
        let nothing = jojobot_domain::log::claims::import::Rows {
            supplied: read.rows.supplied.clone(),
            ..Default::default()
        };
        !read.findings.is_empty() || read.rows != nothing
    };
    if populated {
        return Err(ClaimsImportError::Unmappable(
            "the database holds rows to import, and a fresh log would omit them".into(),
        ));
    }
    begin_a_fresh_log(writer, pool, supplied, at).await
}

/// **Reconcile the build's supply list with the log, every boot.** The import made
/// the supply identity of every record the build supplied at its boot. A later
/// build can supply more, and no import runs for it: this plans over the claims State
/// the seam holds and appends in one batch only the records and declarations the log
/// does not hold. A list the log already holds appends nothing, and no batch.
///
/// **The kinds are not declared here.** [`declare_the_kinds_once`] does that once per
/// boot, before the startup passes, so the State this plans over already holds them.
pub async fn reconcile_supply_list_once(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    shipped: &[DeclaredType],
    ships: &[String],
    at: Timestamp,
    day: jiff::civil::Date,
) -> Result<usize, ClaimsImportError> {
    refuse_two_records_with_one_first_handle(supplied)?;
    let (shipped, ships) = (shipped.to_vec(), ships.to_vec());
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    let supplied = supplied.clone();
    writer
        .run(async move {
            append_over_the_seam(&owner, &pool, at, |state| {
                // **One step**: the records the build supplies, and the types it ships.
                let mut events =
                    jojobot_domain::log::claims::supplied::reconcile(state, &supplied, day);
                events.extend(
                    jojobot_domain::log::claims::import::reconcile_shipped_declarations(
                        state, &shipped, at,
                    ),
                );
                let removed = jojobot_domain::log::claims::import::reconcile_removed_declarations(
                    state, &ships,
                );
                // Info, not warn: a kind an object wears stays declared on every boot, and
                // the upgrade gate fails a boot on any warning.
                for kind in &removed.held_back {
                    tracing::info!(
                        kind = %kind.0,
                        "the build no longer ships this kind and objects still wear it, so its declaration stays"
                    );
                }
                events.extend(removed.events);
                events
            })
            .await
        })
        .await
}

/// Declare the shipped kinds over the kinds the log already holds.
pub async fn declare_the_kinds_once(
    writer: &Writer,
    pool: &MySqlPool,
    at: Timestamp,
) -> Result<usize, ClaimsImportError> {
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    writer
        .run(async move {
            append_over_the_seam(&owner, &pool, at, |state| {
                jojobot_domain::log::claims::import::reconcile_kinds(
                    state,
                    &jojobot_domain::memory::kinds::SHIPPED,
                    &[],
                )
            })
            .await
        })
        .await
}

/// **Append the events `plan` makes over the claims State the seam holds**, and answer
/// how many. The plan reads the State the startup passes are admitted against, so what
/// it appends is in that State when this returns, and the log is not read again. The
/// batch commits through the seam's own staging. An empty plan appends no batch.
async fn append_over_the_seam(
    writer: &Writer,
    pool: &sql::Pool,
    at: Timestamp,
    plan: impl FnOnce(
        &jojobot_domain::log::claims::State,
    ) -> Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
) -> Result<usize, ClaimsImportError> {
    let seam = writer.seam().ok_or_else(|| {
        ClaimsImportError::Store("the event log is not open on this writer".into())
    })?;
    seam.catch_up()
        .await
        .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    let events = seam.read_claims(plan);
    if events.is_empty() {
        return Ok(0);
    }
    let count = events.len();
    let mut tx = pool
        .writer()
        .begin()
        .await
        .map_err(|e| ClaimsImportError::Store(sql::why(&e)))?;
    let pending = seam
        .stage_with(&mut tx, Vec::new(), events, at)
        .await
        .map_err(|e| ClaimsImportError::Refused(e.to_string()))?;
    match sql::commit(tx).await {
        Ok(()) => {
            pending.committed();
            Ok(count)
        }
        Err(error) => {
            pending.unknown();
            Err(sql::store_error::<ClaimsImportError>(error))
        }
    }
}

/// **Two records cannot hold one identity.** An identity derives from the handle a
/// record was first supplied under, so two records naming the same first handle
/// are refused before anything is read or written.
fn refuse_two_records_with_one_first_handle(
    supplied: &Provisions,
) -> Result<(), ClaimsImportError> {
    match supplied.duplicate_first_handle() {
        Some(first) => Err(ClaimsImportError::Unmappable(format!(
            "two supplied records were first supplied under {first:?}"
        ))),
        None => Ok(()),
    }
}

/// The one-time import of stored rows. Only a test or the `testing` feature builds it.
#[cfg(any(test, feature = "testing"))]
mod importer;
#[cfg(any(test, feature = "testing"))]
pub use importer::{DanglingPointer, Diagnostics, import_claims_once};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger_log::LedgerError;

    #[tokio::test]
    async fn a_baseline_only_test_store_assembles_without_legacy_tables() {
        let pool = crate::testing::shared_database("baseline_empty_guard")
            .await
            .unwrap();
        let sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.tables
             WHERE table_schema = DATABASE() AND table_name = 'session'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sessions, 0);
        let store = crate::testing::TestStore::open(&pool).await;
        let id = jojobot_domain::memory::EntityId("thing:alpha".into());
        store
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                id.clone(),
                "Alpha",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        assert!(
            store
                .reads
                .list_entities(None)
                .await
                .unwrap()
                .iter()
                .any(|entity| entity.id == id)
        );
    }

    #[tokio::test]
    async fn a_baseline_store_with_a_memory_row_is_refused_before_its_log_begins() {
        let pool = crate::testing::shared_database("baseline_populated_guard")
            .await
            .unwrap();
        sqlx::query("INSERT INTO entity (id, kind, name, source, boot, prose) VALUES ('thing:alpha', 'thing', 'Alpha', 'fixture', 'on-demand', '')")
            .execute(&pool).await.unwrap();
        let writer = Writer::default();
        let refused = begin_a_fresh_log_of_an_empty_store(
            &writer,
            &pool,
            &Provisions::default(),
            Timestamp::UNIX_EPOCH,
        )
        .await
        .expect_err("a fresh log must not discard the stored row");
        assert!(matches!(refused, ClaimsImportError::Unmappable(_)));
        let name: String = sqlx::query_scalar("SELECT name FROM entity WHERE id = 'thing:alpha'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(name, "Alpha");
        let events: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(events, 0);
        writer.drain().await;
    }

    /// **Which variant each way the seam can refuse to stage the import reaches the
    /// boot as**, and whether a restart can heal it. A batch admission refuses is
    /// a row this build will not take, and a failed read or write of the log is a
    /// failure to reach the store; neither is an event the build cannot read.
    #[test]
    fn a_failure_to_stage_the_import_reaches_the_boot_as_what_it_is() {
        let refused = staging_failed(LedgerError::Refused("a handle nothing binds".into()));
        assert!(
            matches!(refused, ClaimsImportError::Refused(_)),
            "{refused:?}"
        );
        assert!(!refused.heals_on_restart(), "a refused batch fails again");

        let store = staging_failed(LedgerError::Store("connection lost".into()));
        assert!(matches!(store, ClaimsImportError::Store(_)), "{store:?}");
        assert!(
            store.heals_on_restart(),
            "a store error may pass on the next start"
        );

        let unknown = staging_failed(LedgerError::Indeterminate);
        assert!(
            matches!(unknown, ClaimsImportError::Indeterminate),
            "{unknown:?}"
        );
        assert!(unknown.heals_on_restart());

        let taken = staging_failed(LedgerError::Conflict);
        assert!(matches!(taken, ClaimsImportError::Store(_)), "{taken:?}");
        assert!(
            taken.heals_on_restart(),
            "another writer's position is gone on the next start"
        );
    }
}
