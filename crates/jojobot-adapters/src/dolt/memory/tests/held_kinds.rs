//! **What a transaction sees of the kinds is not kept for the store.** A
//! transaction that began before a kind was declared may read the kinds as they
//! stood when it began; the set the store holds for every later call must be
//! what the store declares now.

use super::*;

#[tokio::test]
async fn a_transaction_that_began_before_a_declaration_does_not_leave_its_kinds_behind() {
    let pool = shared_database("heldkindstx")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = DoltMemory::open(pool.clone());
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    // A transaction that has read the kinds, so it holds the view it began with.
    let mut tx = pool.begin().await.expect("a transaction");
    let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kind")
        .fetch_one(&mut *tx)
        .await
        .expect("the transaction reads");
    // A kind is declared while it is open, and the old transaction then asks.
    memory
        .declare_kind("otter", Origin::Declared, Vec::new())
        .await
        .expect("the kind is declared");
    memory
        .own_kinds_in(&mut tx)
        .await
        .expect("the transaction asks");
    tx.rollback().await.expect("the transaction ends");

    let held = memory.own_kinds().await.expect("the store answers");
    assert!(
        held.standing("otter").is_ok(),
        "the store forgot a kind it declared: {held:?}"
    );
}

/// **The kinds an admission asks are the claims State's, not the kind table's.**
/// The State holds a kind object for every shipped kind; the table is the old
/// copy. A table that lacks a kind the State holds must not make a write to that
/// kind an unknown one.
#[tokio::test]
async fn an_admission_asks_the_kinds_the_state_holds_and_not_the_table() {
    let pool = shared_database("kindsfromstate")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    let begun = crate::testing::TestStore::open(&pool).await;
    let store = begun.store.clone();
    let memory = begun.into_folded();
    // The table loses a shipped kind, and a declaration makes the store read the
    // table again; the State, made from the build's own list, still holds it.
    sqlx::query("DELETE FROM kind WHERE token = 'trip'")
        .execute(&pool)
        .await
        .expect("the row is taken out");
    jojobot_domain::memory::Memory::declare_kind(&memory, "otter", Origin::Declared, Vec::new())
        .await
        .expect("a declaration makes the next admission read the table");
    // Asked inside the writer's job, where the State is held, as an admission does.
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
