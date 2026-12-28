//! **The boot passes over the claims log.** It begins a log over an empty store,
//! tells which imports a log has not finished, and
//! reconciles the supply list, the shipped declarations and the kinds with the
//! log at every start. Each runs as a job of the writer, so the log head is the
//! one every family shares. A refusal appends nothing: a crash loop is the cost
//! of silent damage in the log.

use jiff::Timestamp;
use jojobot_domain::log::claims::import::import_completed;
use jojobot_domain::log::projection::Member;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::DeclaredType;
use sqlx::MySqlPool;

use crate::writer::{Writer, sql};

/// What one call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The store was empty, and its log now holds this many claims records.
    Done { events: usize },
    /// The store holds a log or the tables of an earlier release. Nothing was written.
    NotEmpty,
}

/// Why the import appended nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimsImportError {
    /// The store or the log could not be read or written.
    #[error("the claims import could not reach the store: {0}")]
    Store(String),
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
    /// may be gone on the next start; a row the import will not take fails the same
    /// way on every start until a build that takes it.
    pub fn heals_on_restart(&self) -> bool {
        crate::writer::sql::StoreError::unknown(self)
    }
}

/// **What a refusal of the seam to commit is to the boot pass that sent it.** Admission
/// refusing the batch is a row this build will not take: a restart fails the same
/// way until a build that takes it. A failed read or write of the log, a batch
/// whose commit is unknown and another writer's position are failures to reach the
/// store, which a restart may heal.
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

/// **Is the store empty?** Its log holds no batch, and it holds no table but the ones
/// the baseline of this build makes. A store an earlier release served holds that
/// release's tables.
async fn store_is_empty(
    writer: &Writer,
    pool: &sql::Pool,
    tables: &MySqlPool,
) -> Result<bool, ClaimsImportError> {
    let log = writer.shared_log(pool);
    // The head is read on the writer's connection, which takes the one-writer
    // lock first, as the ledger seam's open does.
    let mut tx = pool
        .writer()
        .begin()
        .await
        .map_err(|e| ClaimsImportError::Store(sql::why(&e)))?;
    let head = match log.settle(&mut tx).await {
        Ok(()) => log.head_in(&mut tx).await,
        Err(error) => Err(error),
    };
    let _ = tx.rollback().await;
    if head.map_err(log_failed)? > 0 {
        return Ok(false);
    }
    let others: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
           AND table_name NOT IN ('event_log', 'log_snapshot', 'role_lease_heartbeat',
                                  'schema_migration', 'schema_migration_begun')
           AND table_name NOT LIKE 'dolt\\_%'",
    )
    .fetch_one(tables)
    .await
    .map_err(|e| ClaimsImportError::Store(e.to_string()))?;
    Ok(others == 0)
}

/// **The imports the log does not hold finished**, by name. Every store but an empty
/// one was converted by the release before this one, so all three are finished.
pub fn unfinished_imports(writer: &Writer) -> Result<Vec<&'static str>, ClaimsImportError> {
    let mut unfinished = Vec::new();
    let read = writer.seam().map(|seam| {
        seam.lend_now(&mut |view| {
            unfinished = [
                ("claims", view.claims.import_completed()),
                ("mail", view.mail.import_completed()),
                ("sessions", view.sessions.import_completed()),
            ]
            .into_iter()
            .filter_map(|(name, finished)| (!finished).then_some(name))
            .collect();
        })
    });
    match read {
        Some(()) => Ok(unfinished),
        None => Err(ClaimsImportError::Store(
            "the event log is not open on this writer".into(),
        )),
    }
}

/// **What the log says of a run that no call can write**, with the run's name.
pub fn odd_runs(writer: &Writer) -> Vec<(String, String)> {
    let mut odd = Vec::new();
    if let Some(seam) = writer.seam() {
        seam.lend_now(&mut |view| {
            let named = view.sessions.odd.iter();
            odd = named
                .map(|(run, shape)| (run.0.clone(), shape.clone()))
                .collect();
        });
    }
    odd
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

/// **Begin the log of an empty store**: one batch with the supply identity of each
/// record the build supplies and the events that say the claims, mail and sessions
/// are complete. Appends nothing to a store that is not empty. It reads no row.
pub async fn begin_a_fresh_log(
    writer: &Writer,
    pool: &MySqlPool,
    supplied: &Provisions,
    at: Timestamp,
) -> Result<Imported, ClaimsImportError> {
    refuse_two_records_with_one_first_handle(supplied)?;
    let tables = pool.clone();
    let pool = sql::Pool::from(pool.clone());
    let owner = writer.clone();
    let supplied = supplied.clone();
    writer
        .run(async move {
            if !store_is_empty(&owner, &pool, &tables).await? {
                return Ok(Imported::NotEmpty);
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
        seam.submit_members(members, at)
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
                .unwrap()
                .iter()
                .any(|entity| entity.id == id)
        );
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

    /// **The commit of the import whose answer does not come back** fails the import and
    /// leaves the State behind until the log is read: the log then says whether it holds
    /// the import, and only an import it does not hold can be staged again.
    #[tokio::test]
    async fn an_import_commit_of_unknown_outcome_is_settled_from_the_log() {
        use crate::dolt_log::tests::{lost_commit_reply_proxy_when, unsent_commit_proxy_when};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        for lands in [true, false] {
            let pool = crate::testing::shared_database(&format!("import_commit_{lands}"))
                .await
                .unwrap();
            let armed = Arc::new(AtomicBool::new(false));
            let upstream = pool.connect_options().get_port();
            let (port, dropped, proxy) = if lands {
                lost_commit_reply_proxy_when(upstream, armed.clone()).await
            } else {
                unsent_commit_proxy_when(upstream, armed.clone()).await
            };
            let through = sql::Pool::from(
                sqlx::mysql::MySqlPoolOptions::new()
                    .connect_lazy_with((*pool.connect_options()).clone().port(port)),
            );
            let writer = Writer::default();
            let (owner, job_pool, arm) = (writer.clone(), through.clone(), armed.clone());
            let (failed, behind, seam) = writer
                .run(async move {
                    let seam = owner.ensure_seam(&job_pool).await.expect("the seam opens");
                    arm.store(true, Ordering::SeqCst);
                    let failed =
                        stage_the_import(&owner, &job_pool, Vec::new(), jiff::Timestamp::now())
                            .await;
                    let behind = seam.behind();
                    (failed, behind, seam)
                })
                .await;
            dropped.notified().await;

            assert!(
                matches!(failed, Err(ClaimsImportError::Indeterminate)),
                "lands {lands}: {failed:?}"
            );
            assert!(
                behind,
                "lands {lands}: the failed job left the State current"
            );
            let (owner, job_pool) = (writer.clone(), through.clone());
            let again = writer
                .run(async move {
                    stage_the_import(&owner, &job_pool, Vec::new(), jiff::Timestamp::now()).await
                })
                .await;
            assert_eq!(again.is_ok(), !lands, "lands {lands}: {again:?}");
            assert!(!seam.behind(), "lands {lands}");
            proxy.abort();
        }
    }
}
