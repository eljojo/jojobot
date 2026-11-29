//! **The kinds an admission asks are the claims State's.** The State holds a kind
//! object for every shipped kind, so a job that holds it answers from it and asks
//! the store nothing; a job with no State answers with the kinds this process
//! loaded.

use super::*;

#[tokio::test]
async fn an_admission_asks_the_kinds_the_state_holds_and_not_the_table() {
    let pool = shared_database("kindsfromstate")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let begun = crate::testing::TestStore::open(&pool).await;
    let store = begun.store.clone();
    let memory = begun.into_folded();
    let writer = memory.writer();
    let seam = writer.seam().expect("the log is open");
    let events = seam.read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(
            state,
            "alpha",
            Some(jojobot_domain::memory::types::Origin::Declared),
        )
    });
    writer
        .run(async move {
            seam.submit(Vec::new(), events, jiff::Timestamp::now())
                .await
        })
        .await
        .expect("the custom kind is in the log");
    assert!(KindSet::shipped().standing("alpha").is_err());
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = 'kind'",
    ).fetch_one(&pool).await.expect("the schema reads");
    assert_eq!(tables, 0, "admission needs no kind table");
    let held = memory
        .writer()
        .run(async move { store.own_kinds().await })
        .await
        .expect("the store answers");
    assert!(
        held.standing("alpha").is_ok(),
        "a kind the State holds is a kind: {held:?}"
    );
}
