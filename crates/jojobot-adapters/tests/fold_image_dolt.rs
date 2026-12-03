//! **The in-memory image held to the real store** (decision log 292, 435).
//!
//! The same walk the fake runs in `fold_image_tests`, over a real Dolt store:
//! every kind of write goes through the fold, and after each one every read is
//! asked of the fold and of the store, and the reads the image serves must have
//! made no call to the store.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::served_state::ServedState;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::{EntityId, FactPatch, Guarded, NewEntity, NewFact};

#[path = "support/fold_image_log.rs"]
mod fold_image_log;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_image_answers_as_the_real_store_does_after_every_kind_of_write() {
    // Sabotage: omit one write's live State patch while keeping the log event;
    // the next complete read battery must differ from cold replay.
    let scratch = Scratch::new("image-walk-log");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "imagewalk")
        .await
        .expect("a database of its own");
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let probe = fold_image_log::ReplayProbe {
        writes: &world.writes,
        reads: &world.reads,
        pool: &pool,
        writer: world.writer(),
    };
    fold_image_log::walk_every_kind_of_write(&probe).await;
    drop(world);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_and_a_rename_among_holders_leave_the_image_as_the_real_store_answers() {
    // Sabotage: preserve a pre-merge holder target or reorder reverse answers
    // only on replay; intermediate and final read batteries must disagree.
    let scratch = Scratch::new("image-holders-log");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "imageholders")
        .await
        .expect("a database of its own");
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let probe = fold_image_log::ReplayProbe {
        writes: &world.writes,
        reads: &world.reads,
        pool: &pool,
        writer: world.writer(),
    };
    fold_image_log::walk_a_merge_and_a_rename_among_holders(&probe).await;
    fold_image_log::walk_a_merge_among_holders_of_one_name(&probe).await;
    probe.agree("after a cold replay").await;
    let cold = fold_image_log::replayed_reads(&pool).await;
    fold_image_log::the_fold_answers_who_points_at_every_name_as_the_store_does(
        &cold,
        &world.reads,
    )
    .await;
    drop(world);
    server.stop().await;
}

/// **The served State over the real store, loaded from its log and heartbeat home.**
async fn loaded(pool: sqlx::MySqlPool) -> (Arc<DoltMemory>, ServedState) {
    let world = jojobot_adapters::testing::TestStore::open(&pool).await;
    let store = world.store.clone();
    let folded = ServedState::new(world.writer(), Arc::new(store.heartbeat_home()));
    folded
        .load_leases()
        .await
        .expect("the heartbeat home loads");
    folded.rebuild().await.expect("the fold loads");
    // **The shipped declarations the store holds are declared in the log**, as the
    // boot's reconcile makes them before anything is served, so the State holds the
    // declarations the store answers with.
    let shipped = folded
        .reads()
        .declared_types()
        .await
        .expect("the store's types");
    // Every name the build ships, kinds and types, as the boot hands the reconcile.
    let mut names: Vec<String> = shipped.iter().map(|held| held.name.clone()).collect();
    names.extend(
        jojobot_domain::memory::kinds::SHIPPED
            .iter()
            .map(|token| token.to_string()),
    );
    let kinds = jojobot_adapters::dolt::memory::kind_table_rows(&pool)
        .await
        .expect("the store's kinds");
    jojobot_adapters::claims_import::declare_the_kinds_once(
        &folded.writer(),
        &pool,
        Some(kinds.as_slice()),
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
    )
    .await
    .expect("the shipped kinds reach the log");
    jojobot_adapters::claims_import::reconcile_supply_list_once(
        &folded.writer(),
        &pool,
        &jojobot_domain::memory::owned::Provisions::default(),
        &shipped,
        &names,
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
        jiff::civil::date(2026, 9, 1),
    )
    .await
    .expect("the shipped declarations reach the log");
    (store, folded)
}

#[tokio::test]
async fn a_renewals_ages_match_the_native_store_after_fill() {
    let scratch = Scratch::new("renewalages");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "renewalages")
        .await
        .expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let (store, folded) = loaded(pool.clone()).await;
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    let writer = folded.writer();
    // The handle the served process writes through, with the heartbeat home: a plain
    // renewal is kept in place there and appends no write to the claim.
    let writes = jojobot_adapters::follower::served_writes(
        &writer,
        jojobot_domain::clock::Clock::Real,
        &store.heartbeat_home(),
    );
    Box::pin(jojobot_domain::log::claims::job::within(
        job,
        renewal(&writes, &folded.reads()),
    ))
    .await;
    let role = EntityId("role:contract-renew-whole".into());
    let mut counter = pool.acquire().await.expect("the counter connection");
    let before = answered(&mut counter).await;
    let live = folded
        .reads()
        .field_ages(&role)
        .await
        .expect("the live ages");
    assert!(
        live.newest.expect("the signal") >= live.keys[jojobot_domain::session::ROLE_CLAIMED_AT],
        "the signal follows the heartbeat: {live:?}"
    );
    assert_eq!(
        answered(&mut counter).await - before - 1,
        0,
        "the live age read uses the image"
    );
    drop(writes);
    drop(writer);
    drop(folded);
    let (_store, folded) = loaded(pool.clone()).await;
    let before = answered(&mut counter).await;
    assert_eq!(
        folded.reads().field_ages(&role).await.unwrap(),
        live,
        "after fill"
    );
    assert_eq!(
        answered(&mut counter).await - before - 1,
        0,
        "the filled age read uses the image"
    );
    drop(counter);
    server.stop().await;
}

async fn renewal(
    writes: &jojobot_domain::log::claims::Writes,
    reads: &jojobot_domain::log::claims::Reads,
) {
    let bot = EntityId("bot:contract-role-renew-whole".into());
    let role = EntityId("role:contract-renew-whole".into());
    for entity in [
        NewEntity::new(bot.clone(), bot.slug(), "contract-fixture"),
        NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), role.slug(), "contract-fixture")
        },
    ] {
        writes
            .add_entity(entity)
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    let role_fields =
        |claimant: &str, at: jiff::Timestamp| -> std::collections::BTreeMap<String, String> {
            [
                (
                    jojobot_domain::session::ROLE_HOLDER.to_string(),
                    claimant.to_string(),
                ),
                (
                    jojobot_domain::session::ROLE_CLAIMED_AT.to_string(),
                    at.to_string(),
                ),
            ]
            .into_iter()
            .collect()
        };
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let claimed = writes
        .capture(computed(NewFact {
            fields: role_fields("delta", t0),
            ..NewFact::about(role.clone(), "delta claims the role", date(2026, 7, 1))
        }))
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let renewing = |at, extra: FactPatch| {
        computed_patch(FactPatch {
            fields: role_fields("delta", at)
                .into_iter()
                .chain(extra.fields.clone())
                .collect(),
            role_move: Some(jojobot_domain::session::RoleMove {
                kind: jojobot_domain::session::RoleMoveKind::Renew,
                role: role.slug().to_string(),
                claimant: "delta".to_string(),
            }),
            ..extra
        })
    };
    let plain = FactPatch::default();

    // The claim's own words ride in the renewal.
    let at = t0 + jiff::SignedDuration::from_mins(5);
    let worded = writes
        .update_fact(
            &claimed.address(),
            renewing(
                at,
                FactPatch {
                    details: Some("renewed with a note".to_string()),
                    ..plain.clone()
                },
            ),
            &bot,
        )
        .await;
    assert!(
        matches!(worded, Ok(Guarded::Written(_))),
        "a renewal with a note must land: {worded:?}"
    );
    let ages = reads
        .field_ages(&role)
        .await
        .expect("ages after a worded renewal");
    assert!(
        ages.newest.expect("the signal") >= ages.keys[jojobot_domain::session::ROLE_CLAIMED_AT],
        "the worded renewal signal follows its heartbeat: {ages:?}"
    );
    let recalled = reads.recall(&role).await.expect("recall");
    let record = recalled
        .iter()
        .find(|f| f.id == claimed.id)
        .expect("the claim is still there");
    assert_eq!(
        record.details.as_deref(),
        Some("renewed with a note"),
        "the note the renewal carried was dropped: {record:?}"
    );

    // Another key rides in the renewal.
    let at = t0 + jiff::SignedDuration::from_mins(10);
    let keyed = writes
        .update_fact(
            &claimed.address(),
            renewing(
                at,
                computed_patch(FactPatch {
                    fields: [("agent".to_string(), "an-agent-id".to_string())]
                        .into_iter()
                        .collect(),
                    ..plain.clone()
                }),
            ),
            &bot,
        )
        .await;
    assert!(
        matches!(keyed, Ok(Guarded::Written(_))),
        "a renewal with another key must land: {keyed:?}"
    );
    let fields = reads.fields(&role).await.expect("fields");
    assert_eq!(
        fields.get("agent"),
        Some(&"an-agent-id".to_string()),
        "the key the renewal carried was dropped: {fields:?}"
    );
    assert_eq!(
        fields.get(jojobot_domain::session::ROLE_CLAIMED_AT),
        Some(&at.to_string()),
        "and the lease moved with it: {fields:?}"
    );
    let ages = reads
        .field_ages(&role)
        .await
        .expect("ages after a keyed renewal");
    assert!(
        ages.newest.expect("the signal") >= ages.keys[jojobot_domain::session::ROLE_CLAIMED_AT],
        "the keyed renewal signal follows its heartbeat: {ages:?}"
    );

    // The plain renewal still adds no write to the claim.
    let before = reads
        .claim_history(&claimed.address())
        .await
        .expect("the claim's writes are readable")
        .len();
    let renewed = writes
        .update_fact(
            &claimed.address(),
            renewing(t0 + jiff::SignedDuration::from_mins(15), plain),
            &bot,
        )
        .await;
    assert!(
        matches!(renewed, Ok(Guarded::Written(_))),
        "the plain renewal must land: {renewed:?}"
    );
    let after = reads
        .claim_history(&claimed.address())
        .await
        .expect("the claim's writes are readable")
        .len();
    assert_eq!(
        before, after,
        "a plain renewal adds no write to the claim: {before} then {after}"
    );
}

fn computed(mut fact: NewFact) -> NewFact {
    fact.derived = fact.fields.keys().cloned().collect();
    fact
}
fn computed_patch(mut patch: FactPatch) -> FactPatch {
    patch.derived = patch.fields.keys().cloned().collect();
    patch
}

async fn answered(connection: &mut sqlx::MySqlConnection) -> i64 {
    let (_, count): (String, String) = sqlx::query_as("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(connection)
        .await
        .expect("the server counts its statements");
    count.parse().expect("a count")
}
