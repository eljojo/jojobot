//! **A write judges a role's lease by the renewals the heartbeat home holds.** A
//! renewal is no event (rule 743): State can still hold the moment of the claim.
//! Admission must check the newer renewal on the home before a rival can take it.

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{booted, shared_database};
use jojobot_domain::log::claims::lease_home::LeaseHome;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, NewFact};
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};

fn fields_at(holder: &str, at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([
        (ROLE_HOLDER.to_string(), holder.to_string()),
        (ROLE_CLAIMED_AT.to_string(), at.to_string()),
    ])
}

/// **A rival's claim is refused while the holder's renewal is on the home**, though
/// the State was never told of it. The claim was made an hour
/// ago, longer than a lease lasts; the renewal is a few minutes old.
#[tokio::test]
async fn a_rival_cannot_take_a_role_whose_renewal_the_state_was_never_told_of() {
    let pool = shared_database("leasefresh")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let writes = memory.writes.clone();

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
    writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    let (key, claimed_in_state) = memory
        .reads
        .at(|state| {
            let object = state.resolve(role.as_str()).expect("the role is held");
            (
                jojobot_domain::log::claims::patch_write::storage_key_in(state, object),
                state.fields(object, &state.declared_types_shared())[ROLE_CLAIMED_AT].clone(),
            )
        })
        .expect("the State reads");
    assert_eq!(claimed_in_state, claimed.to_string());
    memory
        .home
        .keep(&key, &renewed_at.to_string())
        .await
        .expect("the heartbeat home keeps the renewal");
    let still_claimed = memory
        .reads
        .at(|state| {
            let object = state.resolve(role.as_str()).expect("the role is held");
            state.fields(object, &state.declared_types_shared())[ROLE_CLAIMED_AT].clone()
        })
        .expect("the State reads without loading the home");
    assert_eq!(
        still_claimed,
        claimed.to_string(),
        "the State was not told of the renewal"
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
    let held = memory
        .reads
        .at(|state| {
            let object = state.resolve(role.as_str()).expect("the role is held");
            state.fields(object, &state.declared_types_shared())[ROLE_HOLDER].clone()
        })
        .expect("the State reads");
    assert_eq!(held, "delta", "a refused claim lands nothing");
    memory
        .home
        .keep(&key, &claimed.to_string())
        .await
        .expect("the home now holds an expired renewal");
    let taken = writes
        .capture(NewFact {
            fields: fields_at("gamma", now),
            derived: fields_at("gamma", now).into_keys().collect(),
            ..NewFact::about(
                role.clone(),
                "gamma takes the expired role",
                date(2026, 9, 1),
            )
        })
        .await
        .expect("the expired lease can be taken")
        .written()
        .expect("the claim is not blocked");
    assert_eq!(taken.fields[ROLE_HOLDER], "gamma");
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
    let before = jojobot_adapters::testing::TestStore::open(&pool).await;
    let before_writes = before.writes.clone();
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
    // The first writer holds the log's one-writer lock until every handle of it is gone.
    let before_writer = before.writer();
    before_writer.drain().await;
    drop(before_writes);
    drop(before);
    drop(before_writer);
    let after = jojobot_adapters::testing::TestStore::over_begun_log(&pool).await;
    let after_writes = after.writes.clone();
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
    let before = jojobot_adapters::testing::TestStore::open(&pool).await;
    let before_writes = before.writes.clone();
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
    let key: String = {
        let object_key = before
            .reads
            .at(|state| {
                let object = state
                    .resolve(role.as_str())
                    .expect("the State holds the role")
                    .clone();
                jojobot_domain::log::claims::patch_write::storage_key_in(state, &object)
            })
            .expect("the State is read");
        object_key.as_str().to_string()
    };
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
    // The first writer holds the log's one-writer lock until every handle of it is gone.
    let before_writer = before.writer();
    before_writer.drain().await;
    drop(before_writes);
    drop(before);
    drop(before_writer);
    let after = jojobot_adapters::testing::TestStore::over_begun_log(&pool).await;
    let after_writes = after.writes.clone();
    after
        .load_leases(&after.home)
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
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let memory_writes = memory.writes.clone();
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

    let kept = memory.home.renewals().await.expect("the renewals are read");
    assert_eq!(kept.len(), 1, "one renewal: {kept:?}");
    assert_eq!(
        kept[0].changed_at,
        Some(kept[0].kept_at),
        "the change of a renewal is the moment the home kept it"
    );
}

/// **A renewal made on a stated day is kept on that day.** The process writes and keeps
/// its renewals on one clock, so a case that acts out a day does the same.
#[tokio::test]
async fn a_renewal_on_a_stated_day_is_kept_on_that_day() {
    let pool = shared_database("leaseday")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let day = date(2026, 6, 1);
    let clock = jojobot_domain::clock::Clock::stating(day);
    let memory_writes = memory.at(clock);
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
    let claimed = clock.now();
    let claim = memory_writes
        .capture(NewFact {
            fields: fields_at("delta", claimed),
            derived: fields_at("delta", claimed).into_keys().collect(),
            ..NewFact::about(role.clone(), "delta claims the role", day)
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
                at: claimed + jiff::SignedDuration::from_mins(8),
            }
            .patch("lease-stamp"),
            &bot,
        )
        .await
        .expect("the renewal lands");
    assert!(renewed.written().is_some(), "the renewal was blocked");

    let kept = memory.home.renewals().await.expect("the renewals are read");
    assert_eq!(kept.len(), 1, "one renewal: {kept:?}");
    assert_eq!(
        kept[0].kept_at.to_zoned(jiff::tz::TimeZone::UTC).date(),
        day,
        "the home stamps the renewal on the day the writes act out: {kept:?}"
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
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let memory_writes = memory.writes.clone();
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
    let memory = jojobot_adapters::testing::TestStore::open(&pool).await;
    let memory_writes = memory.writes.clone();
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
    let key: String = {
        let object_key = memory
            .reads
            .at(|state| {
                let object = state
                    .resolve(role.as_str())
                    .expect("the State holds the role")
                    .clone();
                jojobot_domain::log::claims::patch_write::storage_key_in(state, &object)
            })
            .expect("the State is read");
        object_key.as_str().to_string()
    };
    let versions = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM entity_write")
            .fetch_one(&pool)
            .await
            .expect("a count")
    };
    let before = versions().await;

    let home = memory.home.clone();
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

/// **A load over a State that lends nothing is an error that names the table**, so a boot
/// stops there and never serves a role without its renewals. The home itself reads.
#[tokio::test]
async fn a_load_the_state_cannot_take_is_an_error() {
    let pool = shared_database("leasenostate")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    let home = jojobot_adapters::dolt::lease_note::HeartbeatHome::open(
        pool.clone(),
        jojobot_domain::clock::Clock::Real,
    );
    home.renewals().await.expect("the home reads");
    // No ledger is open on this writer, so it lends no State.
    let state = jojobot_adapters::served_state::ServedState::over(
        jojobot_adapters::writer::Writer::default(),
    );
    let refused = state.load_leases(&home).await;
    assert!(
        matches!(&refused, Err(MemoryError::Store(said)) if said.contains("role_lease_heartbeat")),
        "{refused:?}"
    );
}
