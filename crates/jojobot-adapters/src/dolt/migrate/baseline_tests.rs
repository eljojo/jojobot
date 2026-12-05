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

fn final_golden() -> serde_json::Value {
    let mut golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/baseline-1.golden.json")).unwrap();
    // The first post-cut migration drops kind; the recorded cut still has it.
    for section in ["tables", "columns", "indexes"] {
        golden[section]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["TABLE_NAME"] != "kind");
    }
    golden
}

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
        let version = version.as_str().unwrap();
        if complete || version != "0131_event_log_batch_checksum" {
            record(pool, version).await.unwrap();
        }
    }
}

#[tokio::test]
async fn an_empty_store_starts_from_the_baseline_and_holds_what_the_ladder_builds() {
    let (_scratch, _dolt, pool) = store("baseline-fresh").await;
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
    assert_eq!(ledger(&pool).await, ["0132_kind_leaves", "baseline-1"]);
    assert_eq!(crate::testing::schema_metadata(&pool).await, final_golden());
}

#[tokio::test]
async fn a_store_at_the_supported_cut_keeps_its_data_and_runs_only_post_cut_migrations() {
    let (_scratch, _dolt, pool) = store("baseline-covered").await;
    cut(&pool, true).await;
    sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('alpha', 'bot:alpha')")
        .execute(&pool)
        .await
        .unwrap();
    let mut before = crate::testing::schema_metadata(&pool).await;
    let held = ledger(&pool).await;
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
    for section in ["tables", "columns", "indexes"] {
        before[section]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["TABLE_NAME"] != "kind");
    }
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    let mut expected = held;
    expected.extend(["0132_kind_leaves".into(), "baseline-1".into()]);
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
    sqlx::query("INSERT INTO entity (id, kind, name, source, boot, prose) VALUES ('thing:alpha', 'thing', 'Alpha', 'fixture', 'on-demand', '')")
        .execute(&pool).await.unwrap();
    let held = ledger(&pool).await;
    let before = crate::testing::schema_metadata(&pool).await;
    assert!(run(&pool).await.unwrap().is_empty());
    assert_eq!(ledger(&pool).await, held);
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    let name: String = sqlx::query_scalar("SELECT name FROM entity WHERE id = 'thing:alpha'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "Alpha");
}

#[tokio::test]
async fn a_partial_ladder_is_refused_naming_the_release_to_run_first() {
    let (_scratch, _dolt, pool) = store("baseline-partial").await;
    cut(&pool, false).await;
    let before = crate::testing::schema_metadata(&pool).await;
    let held = ledger(&pool).await;
    let refused = run(&pool).await.expect_err("the cut is incomplete");
    assert!(refused.to_string().contains("9.3.5"), "{refused}");
    assert_eq!(ledger(&pool).await, held);
    assert_eq!(crate::testing::schema_metadata(&pool).await, before);
    assert!(markers(&pool).await.is_empty());
}

#[tokio::test]
async fn a_baseline_marker_before_any_table_is_reused() {
    let (_scratch, _dolt, pool) = store("baseline-marker").await;
    sqlx::raw_sql(LEDGER).execute(&pool).await.unwrap();
    sqlx::raw_sql(BEGUN).execute(&pool).await.unwrap();
    mark_begun(&pool, "baseline-1").await.unwrap();
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
    assert_eq!(ledger(&pool).await, ["0132_kind_leaves", "baseline-1"]);
    assert!(markers(&pool).await.is_empty());
    assert_eq!(crate::testing::schema_metadata(&pool).await, final_golden());
}

#[tokio::test]
async fn a_start_that_died_inside_the_baseline_applies_it_again() {
    let (_scratch, _dolt, pool) = store("baseline-died").await;
    sqlx::raw_sql(LEDGER).execute(&pool).await.unwrap();
    sqlx::raw_sql(BEGUN).execute(&pool).await.unwrap();
    mark_begun(&pool, "baseline-1").await.unwrap();
    let statements = crate::testing::split_sql_statements(BASELINE.sql);
    sqlx::raw_sql(sqlx::AssertSqlSafe(statements[0].as_str()))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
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

#[tokio::test]
async fn the_shipped_baseline_matches_the_recorded_cut_schema() {
    let (_scratch, _dolt, pool) = store("baseline-golden").await;
    let after_cut = MIGRATIONS
        .iter()
        .position(|migration| migration.version == "0132_kind_leaves")
        .expect("the first migration after the recorded cut");
    apply_with(&pool, &super::BASELINE, &MIGRATIONS[..after_cut])
        .await
        .expect("the fresh store reaches the recorded cut");
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/baseline-1.golden.json")).unwrap();
    assert_eq!(crate::testing::schema_metadata(&pool).await, golden);
    assert!(
        ledger(&pool)
            .await
            .iter()
            .any(|version| version == "baseline-1")
    );
}
