//! The shipped baseline and its supported cut, over real store metadata.

use super::*;
use crate::dolt::tests::free_port;
use crate::testing::Scratch;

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

async fn ledger(pool: &MySqlPool) -> Vec<String> {
    sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
        .fetch_all(pool)
        .await
        .expect("the ledger is readable")
}

async fn markers(pool: &MySqlPool) -> Vec<String> {
    sqlx::query_scalar("SELECT version FROM schema_migration_begun ORDER BY version")
        .fetch_all(pool)
        .await
        .expect("the markers are readable")
}

/// The tables the baseline makes. The recorded cut holds others that no code reads.
const KEPT: [&str; 3] = ["event_log", "log_snapshot", "role_lease_heartbeat"];

fn final_golden() -> serde_json::Value {
    let mut golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/baseline-2.golden.json")).unwrap();
    for section in ["tables", "columns", "indexes"] {
        golden[section]
            .as_array_mut()
            .unwrap()
            .retain(|row| KEPT.iter().any(|table| row["TABLE_NAME"] == *table));
    }
    golden
}

/// A store as release 9.3.6 leaves it when `complete`: the recorded schema without the
/// table its one migration drops, and a ledger that holds the ladder. Otherwise a store
/// as release 9.3.5 leaves it.
async fn cut(pool: &MySqlPool, complete: bool) {
    sqlx::raw_sql(crate::testing::RECORDED_CUT_SCHEMA)
        .execute(pool)
        .await
        .expect("the independent recorded cut schema");
    sqlx::raw_sql(LEDGER).execute(pool).await.unwrap();
    sqlx::raw_sql(BEGUN).execute(pool).await.unwrap();
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/baseline-1.manifest.json")).unwrap();
    for version in manifest["covered_versions"].as_array().unwrap() {
        record(pool, version.as_str().unwrap()).await.unwrap();
    }
    if complete {
        sqlx::raw_sql("DROP TABLE kind")
            .execute(pool)
            .await
            .unwrap();
        record(pool, "0132_kind_leaves").await.unwrap();
    }
}

#[tokio::test]
async fn an_empty_store_starts_from_the_baseline_and_holds_what_the_ladder_builds() {
    let (_scratch, _dolt, pool) = store("baseline-fresh").await;
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(ledger(&pool).await, ["baseline-2"]);
    assert_eq!(crate::testing::schema_metadata(&pool).await, final_golden());
}

#[tokio::test]
async fn a_store_at_the_supported_cut_keeps_its_data() {
    let (_scratch, _dolt, pool) = store("baseline-covered").await;
    cut(&pool, true).await;
    sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('alpha', 'bot:alpha')")
        .execute(&pool)
        .await
        .unwrap();
    let before = crate::testing::schema_metadata(&pool).await;
    let held = ledger(&pool).await;
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    let mut expected = held;
    expected.push("baseline-2".into());
    expected.sort();
    assert_eq!(ledger(&pool).await, expected);
    let owner: String = sqlx::query_scalar("SELECT owner FROM mailbox WHERE name = 'alpha'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owner, "bot:alpha");
    assert!(markers(&pool).await.is_empty());
}

#[tokio::test]
async fn a_restart_over_a_store_at_the_baseline_changes_nothing() {
    let (_scratch, _dolt, pool) = store("baseline-restart").await;
    run(&pool).await.unwrap();
    sqlx::query("INSERT INTO role_lease_heartbeat (role, moment, written_at) VALUES ('alpha', 'beta', 'gamma')")
        .execute(&pool)
        .await
        .unwrap();
    let held = ledger(&pool).await;
    let before = crate::testing::schema_metadata(&pool).await;
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(ledger(&pool).await, held);
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    let moment: String =
        sqlx::query_scalar("SELECT moment FROM role_lease_heartbeat WHERE role = 'alpha'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(moment, "beta");
}

#[tokio::test]
async fn a_partial_ladder_is_refused_naming_the_release_to_run_first() {
    let (_scratch, _dolt, pool) = store("baseline-partial").await;
    cut(&pool, false).await;
    sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('alpha', 'bot:alpha')")
        .execute(&pool)
        .await
        .unwrap();
    let before = crate::testing::schema_metadata(&pool).await;
    let held = ledger(&pool).await;
    let refused = run(&pool).await.expect_err("the cut is incomplete");
    assert!(refused.to_string().contains("9.3.6"), "{refused}");
    let owner: String = sqlx::query_scalar("SELECT owner FROM mailbox WHERE name = 'alpha'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owner, "bot:alpha");
    assert_eq!(ledger(&pool).await, held);
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    assert!(markers(&pool).await.is_empty());
}

#[tokio::test]
async fn a_baseline_marker_before_any_table_is_reused() {
    let (_scratch, _dolt, pool) = store("baseline-marker").await;
    sqlx::raw_sql(LEDGER).execute(&pool).await.unwrap();
    sqlx::raw_sql(BEGUN).execute(&pool).await.unwrap();
    mark_begun(&pool, "baseline-2").await.unwrap();
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(ledger(&pool).await, ["baseline-2"]);
    assert!(markers(&pool).await.is_empty());
    assert_eq!(crate::testing::schema_metadata(&pool).await, final_golden());
}

#[tokio::test]
async fn a_start_that_died_inside_the_baseline_applies_it_again() {
    let (_scratch, _dolt, pool) = store("baseline-died").await;
    sqlx::raw_sql(LEDGER).execute(&pool).await.unwrap();
    sqlx::raw_sql(BEGUN).execute(&pool).await.unwrap();
    mark_begun(&pool, "baseline-2").await.unwrap();
    let statements = crate::testing::split_sql_statements(BASELINE.sql);
    sqlx::raw_sql(sqlx::AssertSqlSafe(statements[0].as_str()))
        .execute(&pool)
        .await
        .unwrap();
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(crate::testing::schema_metadata(&pool).await, final_golden());
    assert!(markers(&pool).await.is_empty());
}

#[tokio::test]
async fn tables_no_migration_recorded_are_refused_and_left() {
    let (_scratch, _dolt, pool) = store("baseline-stranger").await;
    sqlx::raw_sql("CREATE TABLE stranger (x INT)")
        .execute(&pool)
        .await
        .unwrap();
    assert!(run(&pool).await.is_err());
    assert!(object_exists(&pool, "stranger").await.unwrap());
    assert!(ledger(&pool).await.is_empty());
    assert!(markers(&pool).await.is_empty());
}
