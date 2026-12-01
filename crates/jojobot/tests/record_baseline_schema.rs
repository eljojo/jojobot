//! CI records the deployed cut's schema without exporting its rows.

use std::collections::BTreeMap;
use std::path::Path;

use jojobot_adapters::testing::{Scratch, free_port, split_sql_statements, start_unhurried};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Column, MySqlPool, Row};

async fn metadata(pool: &MySqlPool, query: &'static str) -> Vec<BTreeMap<String, Option<String>>> {
    sqlx::query(query)
        .fetch_all(pool)
        .await
        .expect("the schema metadata reads")
        .into_iter()
        .map(|row| {
            row.columns()
                .iter()
                .map(|column| {
                    (
                        column.name().to_owned(),
                        row.try_get::<Option<String>, _>(column.name())
                            .expect("metadata cells are strings or NULL"),
                    )
                })
                .collect()
        })
        .collect()
}

async fn schema(pool: &MySqlPool) -> Value {
    let tables = metadata(
        pool,
        "SELECT table_name, engine, table_collation
         FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name",
    )
    .await;
    let columns = metadata(
        pool,
        "SELECT table_name, column_name, CAST(ordinal_position AS CHAR) AS ordinal_position,
                column_type, is_nullable, CAST(column_default AS CHAR) AS column_default,
                extra, collation_name
         FROM information_schema.columns c
         WHERE table_schema = DATABASE()
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name, c.ordinal_position",
    )
    .await;
    let indexes = metadata(
        pool,
        "SELECT table_name, index_name, CAST(non_unique AS CHAR) AS non_unique,
                CAST(seq_in_index AS CHAR) AS seq_in_index, column_name,
                CAST(sub_part AS CHAR) AS sub_part, collation, index_type
         FROM information_schema.statistics s
         WHERE table_schema = DATABASE()
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name, index_name, s.seq_in_index",
    )
    .await;
    json!({"tables": tables, "columns": columns, "indexes": indexes})
}

#[tokio::test]
#[ignore = "CI only, through scripts/record-baseline-schema"]
async fn record_the_baseline_schema() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let fixture = std::env::var("UPGRADE_FIXTURE_DIR").expect("the cut's CI fixture");
    let output = std::env::var("BASELINE_SCHEMA_DIR").expect("the schema artifact directory");
    let output = Path::new(&output);
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(output.join("manifest.json")).unwrap()).unwrap();
    let recorded = std::fs::read_to_string(Path::new(&fixture).join("ref.txt")).unwrap();
    assert_eq!(manifest["cut_commit"].as_str(), Some(recorded.trim()));

    let scratch = Scratch::new("baseline-schema");
    let store = start_unhurried(&scratch.0.join("db"), free_port())
        .await
        .expect("a disposable store receives the cut");
    let dump = std::fs::read_to_string(Path::new(&fixture).join("doltdump.sql")).unwrap();
    for statement in split_sql_statements(&dump) {
        sqlx::raw_sql(AssertSqlSafe(statement.as_str()))
            .execute(store.pool())
            .await
            .expect("the cut fixture restores");
    }
    let pool = store.database("jojobot").await.unwrap();
    let held: Vec<String> =
        sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut covered: Vec<String> =
        serde_json::from_value(manifest["covered_versions"].clone()).unwrap();
    covered.sort();
    assert_eq!(held, covered, "the fixture must hold the complete cut");

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
           AND table_name NOT IN ('schema_migration', 'schema_migration_begun')
           AND LEFT(table_name, 5) <> 'dolt_'
         ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(!tables.is_empty());
    let mut sql = String::new();
    for table in &tables {
        let quoted = table.replace('`', "``");
        let row = sqlx::query(AssertSqlSafe(format!("SHOW CREATE TABLE `{quoted}`")))
            .fetch_one(&pool)
            .await
            .unwrap();
        let statement: String = row.get(1);
        sql.push_str(statement.trim_end_matches(';'));
        sql.push_str(";\n\n");
    }
    let golden = schema(&pool).await;

    let fresh = store.database("baseline_schema_probe").await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(sql.as_str()))
        .execute(&fresh)
        .await
        .expect("the exported SQL recreates the schema");
    assert_eq!(schema(&fresh).await, golden);
    for table in &tables {
        let quoted = table.replace('`', "``");
        let rows: i64 =
            sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM `{quoted}`")))
                .fetch_one(&fresh)
                .await
                .unwrap();
        assert_eq!(rows, 0, "a schema export must not copy rows of {table}");
    }
    // A real omitted table must change the golden, not only its text file.
    sqlx::query("DROP TABLE event_log")
        .execute(&fresh)
        .await
        .unwrap();
    assert_ne!(schema(&fresh).await, golden);

    std::fs::write(output.join("cut-schema.sql"), sql).unwrap();
    std::fs::write(
        output.join("information-schema.json"),
        format!("{}\n", serde_json::to_string_pretty(&golden).unwrap()),
    )
    .unwrap();
    manifest["stage"] = json!("deployed-cut");
    manifest["tables"] = json!(tables);
    std::fs::write(
        output.join("manifest.json"),
        format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap()),
    )
    .unwrap();
    eprintln!("recorded the schema of {} tables", tables.len());
}
