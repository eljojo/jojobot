//! **The boot passes over the claims log.** It begins a fresh log from the
//! supply list of the build, tells whether a log already holds an import, and
//! reconciles the supply list, the shipped declarations and the kinds with the
//! log at every start. Each runs as a job of the writer, so the log head is the
//! one every family shares. A refusal appends nothing: a crash loop is the cost
//! of silent damage in the log.

use jiff::Timestamp;
use jojobot_domain::log::Position;
use jojobot_domain::log::claims::import::import_completed;
use jojobot_domain::log::projection::Member;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;
use sqlx::MySqlPool;

use crate::claims_log::codec;
use crate::replica::READ_BOUND;
use crate::writer::{Writer, sql};

/// What one call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The log held no claims event, and now holds this many.
    Done { events: usize },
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
        crate::writer::sql::StoreError::unknown(self)
    }
}

/// **What a refusal of the seam to commit is to the boot pass that sent it.** Admission
/// refusing the batch is a row this build will not take: a restart fails the same
/// way until a build that takes it. A failed read or write of the log, a batch
/// whose commit is unknown and another writer's position are failures to reach the
/// store, which a restart may heal. None of them is an event the build cannot read.
fn seam_failed(error: crate::ledger_log::LedgerError) -> ClaimsImportError {
    use crate::ledger_log::LedgerError;
    match error {
        LedgerError::Refused(why) => ClaimsImportError::Refused(why),
        LedgerError::Store(why) => ClaimsImportError::Store(why),
        LedgerError::Indeterminate => ClaimsImportError::Indeterminate,
        LedgerError::Conflict => ClaimsImportError::Store(error.to_string()),
    }
}

impl crate::writer::sql::StoreError for ClaimsImportError {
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
    let settled = log.settle(&mut tx).await;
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
/// until the log holds one, the seam refuses every other claims event. The stage
/// and commit that begin a fresh log.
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
        .map_err(seam_failed)?;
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
/// the supply identity of each record the build supplies and the event that says
/// the import ran to its end, so the claims State answers from the first read.
/// Appends nothing when the log already holds a claims event. It reads no table and
/// imports nothing.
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
            Ok(Imported::Done { events: mapped })
        })
        .await
}

/// **[`begin_a_fresh_log`] that refuses a store holding a row to import**
/// ([`ClaimsImportError::Unmappable`]): a log begun over such a row would omit it
/// without a word. Its guard asks the retained memory tables whether they hold
/// rows without decoding those rows.
/// Every test store begins its log through this; the serving boot does not.
#[cfg(any(test, feature = "testing"))]
pub async fn begin_a_fresh_log_of_an_empty_store(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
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
    if held != 0 {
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
    supplied: &Provisions,
    shipped: &[DeclaredType],
    ships: &[String],
    at: Timestamp,
    day: jiff::civil::Date,
) -> Result<usize, ClaimsImportError> {
    refuse_two_records_with_one_first_handle(supplied)?;
    let (shipped, ships) = (shipped.to_vec(), ships.to_vec());
    let owner = writer.clone();
    let supplied = supplied.clone();
    writer
        .run(async move {
            append_over_the_seam(&owner, at, |state| {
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
    at: Timestamp,
) -> Result<usize, ClaimsImportError> {
    let owner = writer.clone();
    writer
        .run(async move {
            append_over_the_seam(&owner, at, |state| {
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
/// batch commits as every other write does. An empty plan appends no batch.
async fn append_over_the_seam(
    writer: &Writer,
    at: Timestamp,
    plan: impl FnOnce(
        &jojobot_domain::log::claims::State,
    ) -> Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
) -> Result<usize, ClaimsImportError> {
    let seam = writer.seam().ok_or_else(|| {
        ClaimsImportError::Store("the event log is not open on this writer".into())
    })?;
    seam.catch_up().await.map_err(seam_failed)?;
    let members: Vec<_> = seam
        .read_claims(plan)
        .into_iter()
        .map(Member::Claims)
        .collect();
    let count = members.len();
    if count > 0 {
        seam.submit_members(None, members, at)
            .await
            .map_err(seam_failed)?;
    }
    Ok(count)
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

    /// **The boot reconcile commits through the log port**, as every other write does, so it
    /// needs no row of the store. An append the log did not take is a failure to reach the
    /// store, which the next start may pass, and it leaves the State as it was.
    #[tokio::test]
    async fn the_boot_reconcile_commits_through_the_log_port() {
        use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
        let log = InMemoryLog::default();
        let world = crate::testing::log_harness::LogHarness::bare_over_store(std::sync::Arc::new(
            log.clone(),
        ))
        .await;
        let writer = world.writer();
        let held = world.read_claims(|state| state.declared_kinds().len());
        let shipped = [DeclaredType::new(
            "pledge",
            vec![jojobot_domain::memory::types::Field::new(
                "witness",
                jojobot_domain::memory::types::ValueType::Text,
            )],
        )];
        let supplied = Provisions::default();
        let reconcile = || {
            reconcile_supply_list_once(
                &writer,
                &supplied,
                &shipped,
                &[],
                Timestamp::UNIX_EPOCH,
                jiff::civil::date(1970, 1, 1),
            )
        };
        let pledge = || {
            world.read_claims(|state| {
                state
                    .declared(&jojobot_domain::log::ObjectId("pledge".into()))
                    .is_some()
            })
        };

        log.inject(Fault::BetweenMembers).await;
        let lost = reconcile().await.expect_err("the log took nothing");
        assert!(lost.heals_on_restart(), "{lost:?}");
        assert!(!pledge());

        assert_eq!(reconcile().await, Ok(1));
        assert!(pledge());
        assert_eq!(
            reconcile().await,
            Ok(0),
            "a list the log holds appends nothing"
        );
        assert_eq!(
            world.read_claims(|state| state.declared_kinds().len()),
            held
        );
    }

    /// **Which variant each way the seam can refuse to stage the import reaches the
    /// boot as**, and whether a restart can heal it. A batch admission refuses is
    /// a row this build will not take, and a failed read or write of the log is a
    /// failure to reach the store; neither is an event the build cannot read.
    #[test]
    fn a_failure_to_stage_the_import_reaches_the_boot_as_what_it_is() {
        let refused = seam_failed(LedgerError::Refused("a handle nothing binds".into()));
        assert!(
            matches!(refused, ClaimsImportError::Refused(_)),
            "{refused:?}"
        );
        assert!(!refused.heals_on_restart(), "a refused batch fails again");

        let store = seam_failed(LedgerError::Store("connection lost".into()));
        assert!(matches!(store, ClaimsImportError::Store(_)), "{store:?}");
        assert!(
            store.heals_on_restart(),
            "a store error may pass on the next start"
        );

        let unknown = seam_failed(LedgerError::Indeterminate);
        assert!(
            matches!(unknown, ClaimsImportError::Indeterminate),
            "{unknown:?}"
        );
        assert!(unknown.heals_on_restart());

        let taken = seam_failed(LedgerError::Conflict);
        assert!(matches!(taken, ClaimsImportError::Store(_)), "{taken:?}");
        assert!(
            taken.heals_on_restart(),
            "another writer's position is gone on the next start"
        );
    }
}
