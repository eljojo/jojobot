//! **A store's refusal reaches the log sink in an integration binary.**
//!
//! The error a caller sees keeps the store's own words out (rule 53), so the log
//! is the only place the cause of a refusal can be read. A test binary that
//! starts a store with no sink installed drops that event. This file is a binary
//! of its own, with no `cfg(test)` of the library under it, which is the shape
//! every integration suite and every other crate's tests have.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{free_port, store_log};

#[tokio::test]
async fn a_refused_migration_is_in_the_log_with_the_stores_own_words() {
    let scratch = jojobot_adapters::testing::scratch_path("jojobot-store-log");
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let mut store = Dolt::start(&scratch, free_port())
        .await
        .expect("the store comes up");
    let admin = store.database("refused").await.expect("a database");
    sqlx::raw_sql("CREATE USER 'alpha'@'%'")
        .execute(&admin)
        .await
        .expect("the migration user");
    sqlx::raw_sql("GRANT SELECT ON refused.* TO 'alpha'@'%'")
        .execute(&admin)
        .await
        .expect("the user can read but cannot create a table");
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_with(admin.connect_options().as_ref().clone().username("alpha"))
        .await
        .expect("the restricted migration connection");

    let refused = migrate::run(&pool)
        .await
        .expect_err("the ledger's CREATE is denied");
    assert!(
        matches!(&refused, migrate::MigrateError::Failed { version, .. } if version == "the ledger"),
        "{refused}"
    );

    let logged = store_log();
    assert!(
        logged.contains("the ledger"),
        "the refusal names its step in the log: {logged:?}"
    );
    assert!(
        logged.contains("1142") && logged.contains("denied"),
        "the log carries the store's own words, which the error does not: {logged:?}"
    );

    sqlx::raw_sql("GRANT ALL ON refused.* TO 'alpha'@'%'")
        .execute(&admin)
        .await
        .expect("the retry control grants the rest");
    migrate::run(&pool).await.expect("the same user now starts");
    pool.close().await;
    store.stop().await;
    let _ = std::fs::remove_dir_all(&scratch);
}
