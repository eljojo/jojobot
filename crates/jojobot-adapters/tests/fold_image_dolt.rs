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
use jojobot_adapters::fold_battery::{
    Probe, agree_after_a_reload, the_fold_answers_who_points_at_every_name_as_the_store_does,
    walk_a_merge_among_holders_of_one_name, walk_a_merge_and_a_rename_among_holders,
    walk_every_kind_of_write,
};
use jojobot_adapters::testing::shared_database;
use jojobot_domain::memory::{EntityId, Memory};

/// The reads the image serves. Each is added in the commit that switches it.
const SWITCHED: &[&str] = &[
    "list_entities",
    "former_handles",
    "declared_types",
    "declared_kinds",
    "recall",
    "merge_events",
    "fields",
    "field_ages",
    "claim_histories",
    "claim_history",
    "scan_entity",
    "scan",
    "history",
    "keys_kept_off_the_thing",
    "key_trails",
    "backing",
    "built_on",
    "referring_to",
    "children",
    "thought_writers",
    "entity_history",
    "write_summary",
];

/// **A fold over the real store, loaded, with a counter between them.**
async fn loaded(pool: sqlx::MySqlPool) -> (Arc<DoltMemory>, Arc<Counted>, Folded) {
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    jojobot_adapters::testing::import_claims_now(&pool).await;
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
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
    jojobot_adapters::claims_import::reconcile_with_kind_table(
        &folded.writer(),
        &pool,
        &jojobot_domain::memory::owned::Provisions::default(),
        &shipped,
        &names,
        &kinds,
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
        jiff::civil::date(2026, 9, 1),
    )
    .await
    .expect("the shipped declarations reach the log");
    (store, counted, folded)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_image_answers_as_the_real_store_does_after_every_kind_of_write() {
    let pool = shared_database("walk")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let (store, counted, folded) = loaded(pool).await;
    let probe = Probe {
        folded: &folded,
        direct: &*store,
        counted: &counted,
        switched: SWITCHED,
        kept_off_misses_are_empty: true,
        last_signal: Default::default(),
    };
    walk_every_kind_of_write(&probe).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_and_a_rename_among_holders_leave_the_image_as_the_real_store_answers() {
    let pool = shared_database("holders")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let (store, counted, folded) = loaded(pool).await;
    let probe = Probe {
        folded: &folded,
        direct: &*store,
        counted: &counted,
        switched: SWITCHED,
        kept_off_misses_are_empty: true,
        last_signal: Default::default(),
    };
    walk_a_merge_and_a_rename_among_holders(&probe).await;
    walk_a_merge_among_holders_of_one_name(&probe).await;
    let fresh = Folded::new(counted.clone()).with_writer(folded.writer());
    fresh.rebuild().await.expect("the fold loads again");
    agree_after_a_reload(&fresh, &*store).await;
    // Whether the real store holds engine records that point at names is not assumed: the case
    // requires the ordinary records to outnumber them, and every name to answer as the store does.
    the_fold_answers_who_points_at_every_name_as_the_store_does(&fresh, &*store).await;
}

#[tokio::test]
async fn a_renewals_ages_match_the_native_store_after_fill() {
    let pool = shared_database("renewalages").await.expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let (store, counted, folded) = loaded(pool).await;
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
    let native = store.field_ages(&role).await.expect("the stored ages");
    assert!(
        native.newest.expect("the signal") > native.keys[jojobot_domain::session::ROLE_CLAIMED_AT],
        "the store's signal follows its heartbeat: {native:?}"
    );
    counted.reset();
    assert_eq!(folded.field_ages(&role).await.unwrap(), native, "live");
    assert_eq!(counted.calls(), 0, "the live age read uses the image");
    folded.rebuild().await.expect("the image fills");
    counted.reset();
    assert_eq!(
        folded.field_ages(&role).await.unwrap(),
        native,
        "after fill"
    );
    assert_eq!(counted.calls(), 0, "the filled age read uses the image");
}
