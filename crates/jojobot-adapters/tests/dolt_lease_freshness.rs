//! **A write judges a role's lease by the renewals the heartbeat home holds.** A
//! renewal is no event (rule 743): the State learns of it from the fold's read of the
//! home. When that read fails, the State still serves the moment of the claim until a
//! fill reads the home again. A rival's claim decided in that gap would take the role
//! from a holder whose renewal is on the home.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::civil::date;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{booted, shared_database};
use jojobot_domain::memory::{EntityId, Memory, MemoryError, NewEntity, NewFact};
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

fn fields_at(holder: &str, at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([
        (ROLE_HOLDER.to_string(), holder.to_string()),
        (ROLE_CLAIMED_AT.to_string(), at.to_string()),
    ])
}

/// **The real store, but the one read of a role a renewal makes after it lands fails
/// once the case arms it**, and every other read answers.
struct HomeReadFailsOnce {
    store: Arc<DoltMemory>,
    armed: AtomicBool,
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = store)]
impl Memory for HomeReadFailsOnce {
    async fn lease_renewals(
        &self,
        only: Option<&EntityId>,
    ) -> Result<Vec<jojobot_domain::session::LeaseRenewal>, MemoryError> {
        if only.is_some() && self.armed.swap(false, Ordering::SeqCst) {
            return Err(MemoryError::Store(
                "the heartbeat home cannot be read".into(),
            ));
        }
        Memory::lease_renewals(&*self.store, only).await
    }
}

/// **A rival's claim is refused while the holder's renewal is on the home**, though
/// the read that would have told the State of it failed. The claim was made an hour
/// ago, longer than a lease lasts; the renewal is a few minutes old.
#[tokio::test]
async fn a_rival_cannot_take_a_role_whose_renewal_the_state_was_never_told_of() {
    let pool = shared_database("leasefresh")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let flaky = Arc::new(HomeReadFailsOnce {
        store: Arc::new(DoltMemory::open(pool.clone()).journaled()),
        armed: AtomicBool::new(false),
    });
    let folded = Folded::new(flaky.clone());
    jojobot_adapters::testing::open_seam(&folded.writer(), &pool).await;
    folded.rebuild().await.expect("the fold loads");
    let writer = folded.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());

    let bot = EntityId("bot:contract-lease-holder".into());
    writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_mins(60);
    let renewed_at = now - jiff::SignedDuration::from_mins(5);
    let claim = writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    // The renewal lands on the home and the read that tells the State of it fails.
    flaky.armed.store(true, Ordering::SeqCst);
    let renewed = writes
        .update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: renewed_at,
            }
            .patch("lease-stamp"),
            &bot,
        )
        .await;
    assert!(
        matches!(&renewed, Err(MemoryError::FoldBehind { .. })),
        "the failed read was swallowed: {renewed:?}"
    );

    let rival = writes
        .capture(NewFact {
            fields: fields_at("gamma", now),
            derived: fields_at("gamma", now).into_keys().collect(),
            ..NewFact::about(role.clone(), "gamma claims the role", date(2026, 9, 1))
        })
        .await;
    assert!(
        matches!(rival, Err(MemoryError::RoleTaken { .. })),
        "the rival took a role whose holder renewed minutes ago: {rival:?}"
    );
}

/// **A role whose lease is live at a restart keeps it with no heartbeat row.** The
/// claim was made ten minutes ago and nobody renewed it, so the heartbeat home holds
/// nothing of it. A fold started over the same store builds its State from the log,
/// and the claim's own moment is the lease: a rival's claim is refused.
#[tokio::test]
async fn a_role_live_at_a_restart_with_no_heartbeat_row_refuses_a_rival() {
    let pool = shared_database("leaserestart")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let before = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let before_writer = before.writer();
    let before_writes = jojobot_domain::log::claims::Writes::over_log(
        before_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(before_writer.serial());
    let bot = EntityId("bot:contract-lease-holder".into());
    before_writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    before_writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_mins(10);
    before_writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let heartbeat_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM role_lease_heartbeat")
        .fetch_one(&pool)
        .await
        .expect("the heartbeat rows");
    assert_eq!(heartbeat_rows, 0, "nothing renewed the lease");

    // **The restart, as the boot does it**: the first fold is gone, the new writer's
    // ledgers are opened so the fold holds a State built from the log, and the fold is
    // filled.
    drop(before);
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let after = Folded::new(Arc::new(DoltMemory::open(pool.clone()).journaled()));
    let after_writer = after.writer();
    let after_writes = jojobot_domain::log::claims::Writes::over_log(
        after_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(after_writer.serial());
    jojobot_adapters::testing::open_seam(&after.writer(), &pool).await;
    after.rebuild().await.expect("the fold fills");
    let rival = after_writes
        .capture(NewFact {
            fields: fields_at("gamma", now),
            derived: fields_at("gamma", now).into_keys().collect(),
            ..NewFact::about(role.clone(), "gamma claims the role", date(2026, 9, 1))
        })
        .await;
    assert!(
        matches!(rival, Err(MemoryError::RoleTaken { .. })),
        "a rival took a role whose lease was live at the restart: {rival:?}"
    );
}

/// **A role renewed under the old shape keeps its lease through a restart.** The claim
/// is hours old and the heartbeat home holds a renewal from minutes ago, as a renewal
/// of that shape left it. A fold started over the store builds its State from the log,
/// which holds the claim's moment only, and the boot lays the home over it: a rival's
/// claim is refused.
#[tokio::test]
async fn a_role_with_a_heartbeat_row_and_an_old_claim_refuses_a_rival_after_a_restart() {
    let pool = shared_database("leaserowrestart")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let before = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let before_writer = before.writer();
    let before_writes = jojobot_domain::log::claims::Writes::over_log(
        before_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(before_writer.serial());
    let bot = EntityId("bot:contract-lease-holder".into());
    before_writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    before_writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_hours(3);
    let renewed = now - jiff::SignedDuration::from_mins(5);
    before_writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    // The renewal an older build left in the heartbeat home, filed under the role's key.
    let key: String = sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
        .bind(role.as_str())
        .fetch_one(&pool)
        .await
        .expect("the role is stored");
    // Stamped now, after the claim was written: the State serves a renewal only when it
    // was kept after the write of the claim's moment.
    sqlx::query("REPLACE INTO role_lease_heartbeat (role, moment, written_at) VALUES (?, ?, ?)")
        .bind(&key)
        .bind(renewed.to_string())
        .bind(jiff::Timestamp::now().to_string())
        .execute(&pool)
        .await
        .expect("the renewal is on the home");

    // **The restart, as the boot does it**, then the boot's load of the home over the
    // State.
    drop(before);
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let after = Folded::new(Arc::new(DoltMemory::open(pool.clone()).journaled()));
    let after_writer = after.writer();
    let after_writes = jojobot_domain::log::claims::Writes::over_log(
        after_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(after_writer.serial());
    jojobot_adapters::testing::open_seam(&after.writer(), &pool).await;
    after.rebuild().await.expect("the fold fills");
    after
        .load_leases()
        .await
        .expect("the home is laid over the State");
    let rival = after_writes
        .capture(NewFact {
            fields: fields_at("gamma", now),
            derived: fields_at("gamma", now).into_keys().collect(),
            ..NewFact::about(role.clone(), "gamma claims the role", date(2026, 9, 1))
        })
        .await;
    assert!(
        matches!(rival, Err(MemoryError::RoleTaken { .. })),
        "a rival took a role whose renewal the home holds: {rival:?}"
    );
}

/// **A renewal's change moment is the moment the home kept it**, and no version row
/// of the role says so. The role's `entity_write` rows are taken out after the
/// renewal, as a store that no longer writes them holds none, and the renewal the
/// fold reads still carries the moment it was kept as its change.
#[tokio::test]
async fn a_renewals_change_moment_is_the_moment_the_home_kept_it() {
    let pool = shared_database("leasechanged")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let dolt = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let memory_writer = memory.writer();
    let memory_writes = jojobot_domain::log::claims::Writes::over_log(
        memory_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory_writer.serial());
    let bot = EntityId("bot:contract-lease-holder".into());
    memory_writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    memory_writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claimed = now - jiff::SignedDuration::from_mins(10);
    let claim = memory_writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let renewed = memory_writes
        .update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: now - jiff::SignedDuration::from_mins(2),
            }
            .patch("lease-stamp"),
            &bot,
        )
        .await
        .expect("the renewal lands");
    assert!(renewed.written().is_some(), "the renewal was blocked");
    sqlx::query("DELETE FROM entity_write")
        .execute(&pool)
        .await
        .expect("the version rows are taken out");

    let kept = dolt
        .lease_renewals(Some(&role))
        .await
        .expect("the renewals are read");
    assert_eq!(kept.len(), 1, "one renewal: {kept:?}");
    assert_eq!(
        kept[0].changed_at,
        Some(kept[0].kept_at),
        "the change of a renewal is the moment the home kept it"
    );
}

/// **A renewal writes no `entity_write` row.** The row was the signal the old change
/// count read; the fold counts its own changes, and the lease read takes the moment
/// the home kept, so the renewal leaves the version table as it was.
#[tokio::test]
async fn a_renewal_leaves_the_version_rows_of_the_role_as_they_were() {
    let pool = shared_database("leaserowsstop")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let dolt = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let memory_writer = memory.writer();
    let memory_writes = jojobot_domain::log::claims::Writes::over_log(
        memory_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory_writer.serial());
    let bot = EntityId("bot:contract-lease-holder".into());
    memory_writes
        .add_entity(NewEntity::new(
            bot.clone(),
            "Contract Lease Holder",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let role = EntityId("role:contract-lease-stamp".into());
    memory_writes
        .add_entity(NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-stamp", "contract-fixture")
        })
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let now = jiff::Timestamp::now();
    let claim = memory_writes
        .capture(NewFact {
            fields: fields_at("delta", now - jiff::SignedDuration::from_mins(10)),
            derived: fields_at("delta", now).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let versions = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM entity_write")
            .fetch_one(&pool)
            .await
            .expect("a count")
    };
    let before = versions().await;

    let renewed = memory_writes
        .update_fact(
            &claim.address(),
            RoleWrite::Renew {
                claimant: "delta",
                at: now - jiff::SignedDuration::from_mins(2),
            }
            .patch("lease-stamp"),
            &bot,
        )
        .await
        .expect("the renewal lands");
    assert!(renewed.written().is_some(), "the renewal was blocked");

    assert_eq!(
        versions().await,
        before,
        "a renewal appended a version row of the role"
    );
}

/// **The heartbeat home keeps a renewal in place with no version row.** The domain's
/// write bodies renew through it, and a renewal leaves the version table as it was.
#[tokio::test]
async fn the_heartbeat_home_keeps_a_renewal_in_place_without_a_version_row() {
    use jojobot_domain::log::claims::lease_home::LeaseHome;

    let pool = shared_database("leasehomerows")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let dolt = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = jojobot_adapters::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    let memory_writer = memory.writer();
    let memory_writes = jojobot_domain::log::claims::Writes::over_log(
        memory_writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(memory_writer.serial());
    let role = EntityId("role:contract-lease-stamp".into());
    memory_writes
        .add_entity(NewEntity::new(
            role.clone(),
            "lease-stamp",
            "contract-fixture",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let key: String = sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
        .bind(role.as_str())
        .fetch_one(&pool)
        .await
        .expect("the role is stored");
    let versions = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM entity_write")
            .fetch_one(&pool)
            .await
            .expect("a count")
    };
    let before = versions().await;

    let home = dolt.heartbeat_home();
    let moment = jiff::Timestamp::now().to_string();
    home.keep_in_place(&EntityId(key.clone()), &role, &moment, None)
        .await
        .expect("the renewal is kept");

    let kept: String = sqlx::query_scalar("SELECT moment FROM role_lease_heartbeat WHERE role = ?")
        .bind(&key)
        .fetch_one(&pool)
        .await
        .expect("the home holds the renewal");
    assert_eq!(kept, moment, "the renewal is on the home");
    assert_eq!(
        versions().await,
        before,
        "the home appended a version row of the role"
    );
}
