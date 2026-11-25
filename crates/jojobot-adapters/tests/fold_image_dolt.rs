//! **The in-memory image held to the real store** (decision log 292, 435).
//!
//! The same walk the fake runs in `fold_image_tests`, over a real Dolt store:
//! every kind of write goes through the fold, and after each one every read is
//! asked of the fold and of the store, and the reads the image serves must have
//! made no call to the store.

use std::sync::Arc;

use jojobot_adapters::counted::Counted;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::memory::{EntityId, Memory};

/// **A fold over the real store, loaded, with a counter between them.**
async fn loaded(pool: sqlx::MySqlPool) -> (Arc<DoltMemory>, Arc<Counted>, Folded) {
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    let store = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .store;
    let counted = Arc::new(Counted::new(store.clone()));
    let folded = Folded::new(counted.clone());
    jojobot_adapters::testing::open_seam(&folded.writer(), &pool).await;
    folded.rebuild().await.expect("the fold loads");
    // **The shipped declarations the store holds are declared in the log**, as the
    // boot's reconcile makes them before anything is served, so the State holds the
    // declarations the store answers with.
    let shipped = store.declared_types().await.expect("the store's types");
    // Every name the build ships, kinds and types, as the boot hands the reconcile.
    let mut names: Vec<String> = shipped.iter().map(|held| held.name.clone()).collect();
    names.extend(
        jojobot_domain::memory::kinds::SHIPPED
            .iter()
            .map(|token| token.to_string()),
    );
    let kinds = store.declared_kinds().await.expect("the store's kinds");
    jojobot_adapters::claims_import::declare_the_kinds_once(
        &folded.writer(),
        &pool,
        &kinds,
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
    (store, counted, folded)
}

#[tokio::test]
async fn a_renewals_ages_match_the_native_store_after_fill() {
    let pool = shared_database("renewalages").await.expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let (_store, counted, folded) = loaded(pool).await;
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    Box::pin(jojobot_domain::log::claims::job::within(
        job,
        jojobot_domain::memory::testing::contract::a_renewal_that_carries_more_than_the_lease_is_applied_whole(
            &folded,
        ),
    ))
    .await;
    let role = EntityId("role:contract-renew-whole".into());
    counted.reset();
    let live = folded
        .reads()
        .field_ages(&role)
        .await
        .expect("the live ages");
    assert!(
        live.newest.expect("the signal") >= live.keys[jojobot_domain::session::ROLE_CLAIMED_AT],
        "the signal follows the heartbeat: {live:?}"
    );
    assert_eq!(counted.calls(), 0, "the live age read uses the image");
    folded.rebuild().await.expect("the image fills");
    counted.reset();
    assert_eq!(
        folded.reads().field_ages(&role).await.unwrap(),
        live,
        "after fill"
    );
    assert_eq!(counted.calls(), 0, "the filled age read uses the image");
}
