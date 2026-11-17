//! The three retired ledger tables are dropped only when the log holds their rows.
use super::*;
use crate::dolt::tests::free_port;
use crate::testing::{Scratch, plant_ledger_event};
use jojobot_domain::log::{ObjectId, RequestId};
use jojobot_domain::request::events::{LedgerEvent, LegacyRow};

const FIRST_DROP: &str = "0127_request_receipt_leaves";
const TABLES: [&str; 3] = ["request_receipt", "request_part", "app_write"];

/// A store migrated to the version before the first drop, holding the legacy rows
/// of a store that has not imported them: two receipts, one part and one app attempt.
async fn a_store_holding_legacy_rows(label: &str) -> (crate::dolt::Dolt, MySqlPool, Scratch) {
    let scratch = Scratch::new(label);
    let store = crate::dolt::Dolt::start(&scratch.0.clone(), free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("legacy")
        .await
        .expect("a database of its own");
    let at = MIGRATIONS
        .iter()
        .position(|m| m.version == FIRST_DROP)
        .expect("the first drop ships");
    apply(&pool, &MIGRATIONS[..at])
        .await
        .expect("the schema up to the drops");
    for id in ["r1", "r2"] {
        sqlx::query(
            "INSERT INTO request_receipt (bot_key, request_id, verb, args_digest, landed, written_at) \
             VALUES ('bot-key-1', ?, 'capture', 'd', '{}', '2026-11-01T00:00:00.000000000Z')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .expect("a legacy receipt lands");
    }
    sqlx::query(
        "INSERT INTO request_part (bot_key, request_id, part, verb, args_digest, landed, written_at) \
         VALUES ('bot-key-1', 'r1', 'entry', 'journal', 'd', '{}', '2026-11-01T00:00:00.000000000Z')",
    )
    .execute(&pool)
    .await
    .expect("a legacy part lands");
    sqlx::query(
        "INSERT INTO app_write (app_id, event_key, digest, landed, written_at) \
         VALUES ('app-1', 'k1', 'd', '{}', '2026-11-01T00:00:00.000000000Z')",
    )
    .execute(&pool)
    .await
    .expect("a legacy app attempt lands");
    (store, pool, scratch)
}

fn imported(row: LegacyRow) -> LedgerEvent {
    LedgerEvent::Imported { row, generation: 1 }
}

fn at() -> jiff::Timestamp {
    "2026-11-01T00:00:00Z".parse().expect("a time")
}

async fn plant_receipts(pool: &MySqlPool) {
    for id in ["r1", "r2"] {
        plant_ledger_event(
            pool,
            &format!("imported-receipt-{id}"),
            &imported(LegacyRow::RequestReceipt {
                bot_key: ObjectId("bot-key-1".into()),
                request_id: RequestId(id.into()),
                verb: "capture".into(),
                args_digest: "d".into(),
                landed: "{}".into(),
                receipt: None,
                written_at: at(),
            }),
        )
        .await;
    }
}

async fn plant_the_part_and_the_app_attempt(pool: &MySqlPool) {
    plant_ledger_event(
        pool,
        "imported-part",
        &imported(LegacyRow::RequestPart {
            bot_key: ObjectId("bot-key-1".into()),
            request_id: RequestId("r1".into()),
            part: "entry".into(),
            verb: "journal".into(),
            args_digest: "d".into(),
            landed: "{}".into(),
            note: None,
            written_at: at(),
        }),
    )
    .await;
    plant_ledger_event(
        pool,
        "imported-app",
        &imported(LegacyRow::AppWrite {
            app_id: "app-1".into(),
            event_key: "k1".into(),
            digest: "d".into(),
            landed: "{}".into(),
            written_at: at(),
        }),
    )
    .await;
}

async fn standing(pool: &MySqlPool) -> Vec<bool> {
    let mut out = Vec::new();
    for table in TABLES {
        out.push(object_exists(pool, table).await.expect("the schema reads"));
    }
    out
}

/// **A store holding legacy rows and no ledger event is refused, and nothing is
/// dropped.** The refusal names each table's count of rows and of events.
#[tokio::test]
async fn legacy_rows_with_no_ledger_event_refuse_the_drops_and_drop_nothing() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-no-events").await;
    let refused = run(&pool).await.expect_err("the drops are refused");
    let MigrateError::Failed { version, why } = refused;
    assert_eq!(version, FIRST_DROP);
    for (table, rows) in [
        ("request_receipt", 2),
        ("request_part", 1),
        ("app_write", 1),
    ] {
        assert!(
            why.contains(&format!("{table}: {rows} rows, 0 events")),
            "the counts of {table} are named: {why}"
        );
    }
    assert_eq!(standing(&pool).await, [true, true, true]);
    let recorded: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(&pool)
        .await
        .expect("the ledger reads");
    assert!(!recorded.iter().any(|v| v == FIRST_DROP), "{recorded:?}");
    let begun: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .expect("the markers read");
    assert!(
        !begun.iter().any(|v| v == FIRST_DROP),
        "a refusal leaves no marker saying the run died in the window: {begun:?}"
    );
    store.stop().await;
}

/// **Fewer events than rows in ANY one table refuses all three drops.** The receipts are
/// covered, the part and the app attempt are not, and the receipt table still stands.
#[tokio::test]
async fn one_short_table_refuses_every_drop_including_the_covered_one() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-one-short").await;
    plant_receipts(&pool).await;
    let refused = run(&pool).await.expect_err("the drops are refused");
    let MigrateError::Failed { why, .. } = refused;
    assert!(why.contains("request_part: 1 rows, 0 events"), "{why}");
    assert!(
        !why.contains("request_receipt:"),
        "a covered table is not named: {why}"
    );
    assert_eq!(standing(&pool).await, [true, true, true]);
    store.stop().await;
}

/// **A store whose events cover every row drops all three tables.**
#[tokio::test]
async fn events_that_cover_the_rows_let_the_drops_run() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-covered").await;
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    let applied = run(&pool).await.expect("the drops run");
    for version in [
        "0127_request_receipt_leaves",
        "0128_request_part_leaves",
        "0129_app_write_leaves",
    ] {
        assert!(applied.iter().any(|v| v == version), "{applied:?}");
    }
    assert_eq!(standing(&pool).await, [false, false, false]);
    store.stop().await;
}
