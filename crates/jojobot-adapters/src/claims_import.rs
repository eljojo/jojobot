//! **The start's passes over the log.** One begins the log of an empty store, one tells which
//! imports a log has not finished, and one writes where the log differs from what the build
//! ships. Each is a job of the writer. A refusal appends nothing: a start that fails each time is
//! the cost of silent damage in the log.

use jiff::Timestamp;
use jojobot_domain::log::claims::import::import_completed;
use jojobot_domain::log::claims::supply::{Build, differences};
use jojobot_domain::log::command::queued;
use jojobot_domain::log::mail::MailEvent;
use jojobot_domain::log::projection::{Keeper, Member};
use jojobot_domain::log::sessions::SessionEvent;
use jojobot_domain::log::{Event, LogError, Position};
use jojobot_domain::memory::owned::Provisions;
use sqlx::MySqlPool;

use crate::writer::Writer;

/// What one call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The store was empty, and its log now holds this many claims records.
    Done { events: usize },
    /// The store holds a log or the tables of an earlier release. Nothing was written.
    NotEmpty,
}

/// **Whether starting again can pass.** A store that was not reached may answer the next start; a
/// batch that was refused is refused again until a build that takes it.
pub fn heals_on_restart(error: &LogError) -> bool {
    !matches!(error, LogError::Refused(_))
}

/// **Is the store empty?** Its log holds no batch, and it holds no table but the ones
/// the baseline of this build makes. A store an earlier release served holds that
/// release's tables.
async fn store_is_empty(writer: &Writer, tables: &MySqlPool) -> Result<bool, LogError> {
    if writer.now().position != Position(0) {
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
    .map_err(|e| LogError::Store(e.to_string()))?;
    Ok(others == 0)
}

/// **The imports the log does not hold finished**, by name. Every store but an empty
/// one was converted by the release before this one, so all three are finished.
pub fn unfinished_imports(writer: &Writer) -> Vec<&'static str> {
    let now = writer.now();
    let imports = [
        ("claims", now.claims.import_completed()),
        ("mail", now.mail.import_completed()),
        ("sessions", now.sessions.import_completed()),
    ];
    let unfinished = imports.into_iter().filter(|(_, finished)| !finished);
    unfinished.map(|(name, _)| name).collect()
}

/// **What the log says of a run that no call can write**, with the run's name.
pub fn odd_runs(writer: &Writer) -> Vec<(String, String)> {
    let now = writer.now();
    let odd = now.sessions.odd.iter();
    odd.map(|(run, shape)| (run.0.clone(), shape.clone()))
        .collect()
}

/// **Begin the log of an empty store**: one batch with what the build ships and
/// the events that say claims, mail and sessions are complete, so a death cannot leave a new
/// store with some of its families finished and others not. Appends nothing to a store that is
/// not empty.
pub async fn begin_a_fresh_log(
    writer: &Writer,
    pool: &MySqlPool,
    ships: &Build,
    at: Timestamp,
) -> Result<Imported, LogError> {
    refuse_two_records_with_one_first_handle(&ships.supplied)?;
    let (tables, owner, ships) = (pool.clone(), writer.clone(), ships.clone());
    queued(writer, async move {
        if !store_is_empty(&owner, &tables).await? {
            return Ok(Imported::NotEmpty);
        }
        let day = at.to_zoned(jiff::tz::TimeZone::UTC).date();
        let mut claims = differences(&owner.now().claims, &ships, at, day).events;
        let events = claims.len();
        claims.push(import_completed(events));
        let members = claims.into_iter().map(Member::Claims).chain([
            Member::Mail(finishing(MailEvent::MailImportCompleted, at)),
            Member::Sessions(finishing(SessionEvent::SessionsImportCompleted, at)),
        ]);
        owner.submit(members.collect(), at).await?;
        Ok(Imported::Done { events })
    })
    .await
}

/// An event of a family that is complete from the first batch of its log.
fn finishing<P>(payload: P, at: Timestamp) -> Event<P> {
    Event {
        written_at: Some(at),
        ..Event::new("", 0, None, payload)
    }
}

/// **Write where the log differs from what the build ships**, in one batch, and
/// nothing when it does not. `day` is the instance's.
pub async fn compare_once(
    writer: &Writer,
    ships: &Build,
    at: Timestamp,
    day: jiff::civil::Date,
) -> Result<usize, LogError> {
    refuse_two_records_with_one_first_handle(&ships.supplied)?;
    let (owner, ships) = (writer.clone(), ships.clone());
    queued(writer, async move {
        let found = differences(&owner.now().claims, &ships, at, day);
        // Info, not warn: a kind an object wears stays declared on every boot, and
        // the upgrade gate fails a boot on any warning.
        for kind in &found.held_back {
            tracing::info!(
                kind = %kind.0,
                "the build no longer ships this kind and objects still wear it, so its declaration stays"
            );
        }
        let members: Vec<_> = found.events.into_iter().map(Member::Claims).collect();
        let count = members.len();
        if count > 0 {
            owner.submit(members, at).await?;
        }
        Ok(count)
    })
    .await
}

/// **Two records cannot hold one identity.** An identity derives from the handle a
/// record was first supplied under, so two records naming the same first handle
/// are refused before anything is read or written.
fn refuse_two_records_with_one_first_handle(supplied: &Provisions) -> Result<(), LogError> {
    match supplied.duplicate_first_handle() {
        Some(first) => Err(LogError::Refused(format!(
            "two supplied records were first supplied under {first:?}"
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jojobot_domain::memory::types::DeclaredType;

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
        let day = jiff::civil::date(1970, 1, 1);
        // The harness holds no declaration of a kind, so the first comparison writes them.
        compare_once(
            &writer,
            &Build::of(Provisions::default()),
            Timestamp::UNIX_EPOCH,
            day,
        )
        .await
        .expect("the kinds are declared");
        let held = world.read_claims(|state| state.declared_kinds().len());
        let mut ships = Build::of(Provisions::default());
        ships.declarations.push(DeclaredType::new(
            "pledge",
            vec![jojobot_domain::memory::types::Field::new(
                "witness",
                jojobot_domain::memory::types::ValueType::Text,
            )],
        ));
        let reconcile = || compare_once(&writer, &ships, Timestamp::UNIX_EPOCH, day);
        let pledge = || {
            world.read_claims(|state| {
                state
                    .declared(&jojobot_domain::log::ObjectId("pledge".into()))
                    .is_some()
            })
        };

        log.inject(Fault::BetweenMembers).await;
        let lost = reconcile().await.expect_err("the log took nothing");
        assert!(heals_on_restart(&lost), "{lost:?}");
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
}
