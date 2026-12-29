//! **A capture with two missing names is told the first in the decided order, on
//! the real store.** The subject, then the edge's object, then the refs, then the
//! value of a reference-typed field. The cases are the ones the fake runs, and the
//! last is the one the fake does not yet pass.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database, shared_database};
use jojobot_domain::memory::testing::contract;

/// **The real store names a missing subject before it refuses a setting with no
/// value**, the decided order the claims State holds.
#[tokio::test]
async fn dolt_names_a_missing_subject_before_it_judges_a_malformed_write() {
    let scratch = Scratch::new("refusal-order-malformed");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "refusalordermalformed")
        .await
        .expect("a database of the case's own");
    migrate::run(&pool).await.expect("the schema");
    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .port();
    contract::a_missing_subject_is_refused_before_a_setting_with_no_value(&memory).await;
    store.stop().await;
}

#[tokio::test]
async fn dolt_judges_two_missing_names_in_the_decided_order() {
    let pool = shared_database("refusalorder")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .port();
    contract::a_missing_subject_is_refused_before_a_missing_edge_object(&memory).await;
    contract::a_missing_edge_object_is_refused_before_a_missing_ref(&memory).await;
    contract::a_missing_ref_is_refused_before_a_missing_reference_field(&memory).await;
    contract::a_thought_over_its_cap_is_refused_before_a_full_room(&memory).await;
    contract::a_full_room_is_refused_before_a_full_thread(&memory).await;
    contract::a_missing_source_is_refused_before_a_held_role(&memory).await;
    contract::a_write_after_a_merge_is_the_newest_of_its_key(&memory).await;
}
