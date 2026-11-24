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
    jojobot_domain::memory::kinds::load_shipped();
    let begun = crate::testing::TestStore::open(&pool).await;
    let store = begun.store.clone();
    let memory = begun.into_folded();
    // The table loses a shipped kind; the State, made from the build's own list,
    // still holds it, and the answer inside the writer's job is the State's.
    sqlx::query("DELETE FROM kind WHERE token = 'trip'")
        .execute(&pool)
        .await
        .expect("the row is taken out");
    let held = memory
        .writer()
        .run(async move { store.own_kinds().await })
        .await
        .expect("the store answers");
    assert!(
        held.standing("trip").is_ok(),
        "a kind the State holds is a kind: {held:?}"
    );
}
