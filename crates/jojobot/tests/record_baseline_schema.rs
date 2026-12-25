//! CI records the deployed cut's schema without exporting its rows.

use std::path::Path;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{
    Scratch, free_port, load_dump, schema_metadata as schema, start_unhurried,
};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Row};

async fn restore_the_cut(store: &Dolt, fixture: &Path) {
    let home = fixture.join("dolt-home");
    load_dump(store.port(), &home, &fixture.join("doltdump.sql")).await;
}

/// **A recorded cut that holds bytes which are not text restores them**: a
/// compressed snapshot is such a value, and the dump carries it raw.
#[tokio::test]
async fn a_cut_holding_bytes_that_are_not_text_restores() {
    let body: Vec<u8> = (0..=u8::MAX).cycle().take(4096).collect();
    let scratch = Scratch::new("binary-cut");
    let db = scratch.0.join("db");
    let mut source = start_unhurried(&db, free_port())
        .await
        .expect("a store to record");
    sqlx::query("CREATE TABLE held (body longblob NOT NULL)")
        .execute(source.pool())
        .await
        .expect("the table is made");
    sqlx::query("INSERT INTO held VALUES (?)")
        .bind(&body)
        .execute(source.pool())
        .await
        .expect("the bytes are written");
    source.stop().await;
    let dumped = std::process::Command::new("dolt")
        .env("DOLT_ROOT_PATH", &scratch.0)
        .args(["dump", "-r", "sql", "-f", "-fn", "doltdump.sql"])
        .current_dir(db.join("jojobot"))
        .output()
        .expect("dolt dump runs");
    assert!(dumped.status.success(), "dolt dump failed");

    let mut restored = start_unhurried(&scratch.0.join("restored"), free_port())
        .await
        .expect("a store to restore into");
    restore_the_cut(&restored, &db.join("jojobot")).await;
    let held: Vec<u8> = sqlx::query_scalar("SELECT body FROM held")
        .fetch_one(restored.pool())
        .await
        .expect("the restored row reads");
    restored.stop().await;
    assert_eq!(held, body);
}

/// **A cut that does not restore whole stops the recording.**
#[tokio::test]
#[should_panic(expected = "doltdump.sql failed")]
async fn a_cut_with_a_statement_the_store_refuses_does_not_restore() {
    let scratch = Scratch::new("refused-cut");
    std::fs::write(
        scratch.0.join("doltdump.sql"),
        "INSERT INTO `no_such_table` VALUES (1);\n",
    )
    .expect("the cut is written");
    let restored = start_unhurried(&scratch.0.join("db"), free_port())
        .await
        .expect("a store to restore into");
    restore_the_cut(&restored, &scratch.0).await;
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
    restore_the_cut(&store, Path::new(&fixture)).await;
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
