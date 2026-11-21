//! **A merge on a store with no writer is admitted as every merge is.** Such a store
//! is the path of boot passes and seeds; the verb is public, so the answers it gives
//! are the ones a store with a State gives, and a refusal writes no row.

use super::*;
use jojobot_domain::memory::{Memory, MemoryError};

async fn bare(label: &str, handles: &[&str]) -> (DoltMemory, sqlx::MySqlPool) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    for handle in handles {
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(EntityId((*handle).into()), "Fixture", "fixture"),
        )
        .await
        .expect("legacy entity rows");
    }
    (DoltMemory::open(pool.clone()), pool)
}

async fn merged_rows(pool: &sqlx::MySqlPool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM entity WHERE merged_into IS NOT NULL")
        .fetch_one(pool)
        .await
        .expect("the rows count")
}

/// **A side that does not exist, a merge into itself and a document against a thing
/// are refused by the one decision**, and the refusal leaves no fold behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_on_a_store_with_no_writer_is_refused_for_its_sides() {
    let (memory, pool) = bare(
        "bare_merge_sides",
        &["thing:alpha", "thing:beta", "document:alpha"],
    )
    .await;
    let day = date(2026, 10, 4);
    let [alpha, beta, gamma, document] =
        ["thing:alpha", "thing:beta", "thing:gamma", "document:alpha"].map(|h| EntityId(h.into()));

    let missing = memory.merge(&alpha, &gamma, None, day, &alpha, None).await;
    assert!(
        matches!(&missing, Err(MemoryError::UnknownEntity { attempted, .. })
            if attempted == "thing:gamma"),
        "{missing:?}"
    );
    let itself = memory.merge(&alpha, &alpha, None, day, &alpha, None).await;
    assert!(
        matches!(&itself, Err(MemoryError::NothingToMerge { .. })),
        "{itself:?}"
    );
    let mixed = memory
        .merge(&beta, &document, None, day, &alpha, None)
        .await;
    assert!(
        matches!(&mixed, Err(MemoryError::DocumentMergedWithAThing { .. })),
        "{mixed:?}"
    );
    assert_eq!(merged_rows(&pool).await, 0, "no refusal folded a row");
}

/// **A numbering clash is refused on a store with no writer**: the duplicate's member
/// holds a number the survivor does not number by, so the fold would free it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_on_a_store_with_no_writer_is_refused_for_a_number_it_would_free() {
    let (memory, pool) = bare(
        "bare_merge_numbers",
        &["thing:alpha", "thing:beta", "thing:gamma"],
    )
    .await;
    let [alpha, beta, gamma] =
        ["thing:alpha", "thing:beta", "thing:gamma"].map(|h| EntityId(h.into()));
    sqlx::query("UPDATE entity SET parent = ? WHERE id = ?")
        .bind(alpha.as_str())
        .bind(gamma.as_str())
        .execute(&pool)
        .await
        .expect("the member sits under the duplicate");
    for (about, fields) in [
        (&alpha, [("numbers_by", "number")]),
        (&gamma, [("number", "1")]),
    ] {
        let mut fact = NewFact::about(about.clone(), "numbered", date(2026, 10, 1));
        fact.fields = fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        fact.sets = fact.fields.keys().cloned().collect();
        memory
            .capture(fact)
            .await
            .expect("capture")
            .written()
            .expect("the claim lands");
    }
    let refused = memory
        .merge(&alpha, &beta, None, date(2026, 10, 4), &alpha, None)
        .await;
    assert!(
        matches!(&refused, Err(MemoryError::NumberFreed { number: 1, .. })),
        "{refused:?}"
    );
    assert_eq!(merged_rows(&pool).await, 0, "the refusal folded no row");
}

/// **A build without the cases-only feature refuses a merge on a store with no
/// writer seam.** The branch that says so is `cfg(not(any(test, feature =
/// "testing")))`, which no test build compiles, so this pins the answer the
/// function that decides it gives: a store error, which is a refusal and neither a
/// panic nor a merge. The build job of CI compiles the branch itself.
#[test]
fn a_merge_with_no_writer_seam_is_a_store_refusal() {
    assert!(matches!(
        merge_needs_the_writer_seam(),
        MemoryError::Store(_)
    ));
}
