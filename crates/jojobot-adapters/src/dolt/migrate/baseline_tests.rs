//! **The baseline stands in for the ladder it covers, and a store never lands half
//! on either.** Every case runs a real store over a ladder of its own and a
//! baseline that covers the first three of its four versions.
//!
//! **The schema comparison is the golden test's mechanism**: a store the baseline
//! built and a store the whole ladder built must hold the same columns and the
//! same indexes. The cases compare the two stores, so the baseline cannot drift
//! from the ladder it replaces and still pass.

use super::baseline::Baseline;
use super::*;
use crate::dolt::tests::free_port;
use crate::testing::Scratch;

/// The ladder: a table, a column, an index (covered), and a table after them.
const LADDER: &[Migration] = &[
    Migration {
        version: "b0001_pet",
        sql: "CREATE TABLE pet (name VARCHAR(40) NOT NULL, PRIMARY KEY (name))",
        leaves: Leaves::Table("pet"),
    },
    Migration {
        version: "b0002_pet_owner",
        sql: "ALTER TABLE pet ADD COLUMN owner VARCHAR(40) NULL",
        leaves: Leaves::Column("pet", "owner"),
    },
    Migration {
        version: "b0003_pet_by_owner",
        sql: "CREATE INDEX pet_by_owner ON pet (owner)",
        leaves: Leaves::Index("pet", "pet_by_owner"),
    },
    Migration {
        version: "b0004_toy",
        sql: "CREATE TABLE toy (id INT NOT NULL, PRIMARY KEY (id))",
        leaves: Leaves::Table("toy"),
    },
];

/// The baseline: the schema the first three versions leave, as two statements.
const BASELINE: Baseline = Baseline {
    version: "baseline-1",
    sql: "CREATE TABLE pet (name VARCHAR(40) NOT NULL, owner VARCHAR(40) NULL, PRIMARY KEY (name));
          CREATE INDEX pet_by_owner ON pet (owner)",
    covers: &["b0001_pet", "b0002_pet_owner", "b0003_pet_by_owner"],
    run_first: "release-under-test",
};

async fn store(name: &str) -> (Scratch, crate::dolt::Dolt, MySqlPool) {
    let scratch = Scratch::new(name);
    let dolt = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = dolt
        .database("baselined")
        .await
        .expect("a database of its own");
    (scratch, dolt, pool)
}

/// **The store's columns and indexes, sorted, one line each**, leaving out the ledger.
async fn schema_of(pool: &MySqlPool) -> Vec<String> {
    let mut lines: Vec<String> = sqlx::query_scalar(
        "SELECT CONCAT('column ', table_name, '.', column_name, ' ', column_type, ' ', is_nullable)
         FROM information_schema.columns
         WHERE table_schema = DATABASE() AND table_name NOT LIKE 'schema\\_migration%'",
    )
    .fetch_all(pool)
    .await
    .expect("the columns are readable");
    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT CONCAT('index ', table_name, '.', index_name, ' ', non_unique, ' ', column_name)
         FROM information_schema.statistics
         WHERE table_schema = DATABASE() AND table_name NOT LIKE 'schema\\_migration%'",
    )
    .fetch_all(pool)
    .await
    .expect("the indexes are readable");
    lines.extend(indexes);
    lines.sort();
    lines
}

async fn ledger(pool: &MySqlPool) -> Vec<String> {
    sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
        .fetch_all(pool)
        .await
        .expect("the ledger is readable")
}

/// **An empty store applies the baseline, then the versions after it.** Its ledger
/// holds the baseline and the later version, never the covered ones, and its schema is
/// the one the whole ladder builds.
#[tokio::test]
async fn an_empty_store_starts_from_the_baseline_and_holds_what_the_ladder_builds() {
    let (_scratch, dolt, pool) = store("baseline-fresh").await;
    let applied = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the start succeeds");
    assert_eq!(applied, vec!["b0004_toy".to_string()]);
    assert_eq!(ledger(&pool).await, vec!["b0004_toy", "baseline-1"]);

    let by_ladder = dolt.database("byladder").await.expect("a second database");
    apply(&by_ladder, LADDER).await.expect("the ladder applies");
    assert_eq!(schema_of(&pool).await, schema_of(&by_ladder).await);
}

/// **A store the ladder built records the baseline as covered and applies nothing.**
/// This is production's case.
#[tokio::test]
async fn a_store_the_ladder_built_records_the_baseline_and_applies_nothing() {
    let (_scratch, _dolt, pool) = store("baseline-covered").await;
    apply(&pool, LADDER).await.expect("the ladder applies");
    let before = schema_of(&pool).await;

    let applied = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the start succeeds");
    assert!(applied.is_empty(), "nothing is applied: {applied:?}");
    assert!(ledger(&pool).await.contains(&"baseline-1".to_string()));
    assert_eq!(schema_of(&pool).await, before);
}

/// **A restart over a store at the baseline changes nothing.**
#[tokio::test]
async fn a_restart_over_a_store_at_the_baseline_changes_nothing() {
    let (_scratch, _dolt, pool) = store("baseline-restart").await;
    apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the first start");
    let held = ledger(&pool).await;
    assert_eq!(held, vec!["b0004_toy", "baseline-1"]);
    let schema = schema_of(&pool).await;
    sqlx::query("INSERT INTO pet (name, owner) VALUES ('alpha', 'beta')")
        .execute(&pool)
        .await
        .expect("a row before the restart");
    let applied = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the second start");
    assert!(applied.is_empty(), "{applied:?}");
    assert_eq!(ledger(&pool).await, held);
    assert_eq!(schema_of(&pool).await, schema);
    let owner: String = sqlx::query_scalar("SELECT owner FROM pet WHERE name = 'alpha'")
        .fetch_one(&pool)
        .await
        .expect("the restart preserves the row");
    assert_eq!(owner, "beta");
}

/// **A partial ladder is refused, and the refusal names the release that must run first.**
/// Nothing is applied: the store is left as it was.
#[tokio::test]
async fn a_partial_ladder_is_refused_naming_the_release_to_run_first() {
    let (_scratch, _dolt, pool) = store("baseline-partial").await;
    apply(&pool, &LADDER[..2])
        .await
        .expect("part of the ladder");
    let before = schema_of(&pool).await;

    let refused = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect_err("a partial ladder is refused");
    assert!(
        refused.to_string().contains("release-under-test"),
        "the refusal names the release: {refused}"
    );
    assert_eq!(ledger(&pool).await, vec!["b0001_pet", "b0002_pet_owner"]);
    assert_eq!(schema_of(&pool).await, before);
}

#[tokio::test]
async fn a_baseline_marker_before_any_table_is_reused() {
    let (_scratch, _dolt, pool) = store("baseline-marker").await;
    sqlx::raw_sql(LEDGER)
        .execute(&pool)
        .await
        .expect("the ledger");
    sqlx::raw_sql(BEGUN)
        .execute(&pool)
        .await
        .expect("the marker table");
    mark_begun(&pool, "baseline-1")
        .await
        .expect("the runner's committed marker before its schema statement");

    let applied = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the existing marker does not collide with a new one");
    assert_eq!(applied, vec!["b0004_toy".to_string()]);
    assert_eq!(ledger(&pool).await, vec!["b0004_toy", "baseline-1"]);
    let begun: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .expect("the remaining markers");
    assert!(begun.is_empty(), "the completed baseline clears its marker");
}

/// **A start that died inside the baseline is emptied and applied again.** The store held
/// nothing the ledger recorded, so nothing is lost.
#[tokio::test]
async fn a_start_that_died_inside_the_baseline_applies_it_again() {
    let (_scratch, dolt, pool) = store("baseline-died").await;
    // What a death leaves: the ledger tables, the begun marker, and a half-built schema.
    sqlx::raw_sql(LEDGER)
        .execute(&pool)
        .await
        .expect("the ledger");
    sqlx::raw_sql(BEGUN)
        .execute(&pool)
        .await
        .expect("the markers");
    mark_begun(&pool, "baseline-1").await.expect("the marker");
    sqlx::raw_sql(BASELINE.sql.split_once(';').expect("two statements").0)
        .execute(&pool)
        .await
        .expect("the first statement landed before the interruption");

    let applied = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect("the start succeeds");
    assert_eq!(applied, vec!["b0004_toy".to_string()]);

    let by_ladder = dolt.database("byladder").await.expect("a second database");
    apply(&by_ladder, LADDER).await.expect("the ladder applies");
    assert_eq!(schema_of(&pool).await, schema_of(&by_ladder).await);
    let begun: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .expect("the markers are readable");
    assert!(begun.is_empty(), "the marker is gone: {begun:?}");
}

/// **Tables nobody marked are never assumed.** An empty ledger with a table and no begun
/// marker is refused, and the table stays.
#[tokio::test]
async fn tables_no_migration_recorded_are_refused_and_left() {
    let (_scratch, _dolt, pool) = store("baseline-stranger").await;
    sqlx::raw_sql("CREATE TABLE stranger (x INT)")
        .execute(&pool)
        .await
        .expect("a table somebody else made");

    let refused = apply_with(&pool, Some(&BASELINE), LADDER)
        .await
        .expect_err("unmarked tables are refused");
    assert!(refused.to_string().contains("baseline-1"), "{refused}");
    let still: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_name = 'stranger'",
    )
    .fetch_all(&pool)
    .await
    .expect("the tables are readable");
    assert_eq!(still, vec!["stranger".to_string()]);
}
