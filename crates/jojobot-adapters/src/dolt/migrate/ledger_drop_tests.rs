//! The three retired ledger tables are dropped only when the log holds their rows.
use super::*;
use crate::dolt::tests::free_port;
use crate::testing::{Scratch, plant_ledger_event};
use jojobot_domain::log::{ObjectId, RequestId};
use jojobot_domain::request::events::{LedgerEvent, LegacyRow};

const FIRST_DROP: &str = "0128_request_receipt_leaves";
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
    // A case plants events through the log's own write, which names this column.
    let checksum = MIGRATIONS
        .iter()
        .find(|m| m.version == "0131_event_log_batch_checksum")
        .expect("the checksum column ships");
    apply(&pool, std::slice::from_ref(checksum))
        .await
        .expect("the log's columns");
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
        "0128_request_receipt_leaves",
        "0129_request_part_leaves",
        "0130_app_write_leaves",
    ] {
        assert!(applied.iter().any(|v| v == version), "{applied:?}");
    }
    assert_eq!(standing(&pool).await, [false, false, false]);
    store.stop().await;
}

/// **As many events as rows is not enough: the log must hold THESE rows.** The table holds
/// receipts r1 and r2, and the log holds an import of r1 and of r3, so the counts agree and
/// r2 is held nowhere. The drops are refused and the table stands with r2 in it.
#[tokio::test]
async fn as_many_events_as_rows_but_a_different_row_refuses_the_drops() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-other-row").await;
    for id in ["r1", "r3"] {
        plant_ledger_event(
            &pool,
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
    plant_the_part_and_the_app_attempt(&pool).await;
    let refused = run(&pool).await.expect_err("the drops are refused");
    let MigrateError::Failed { version, why } = refused;
    assert_eq!(version, FIRST_DROP);
    assert!(why.contains("request_receipt: 2 rows, 1 events"), "{why}");
    assert!(
        !why.contains("request_part:"),
        "a covered table is not named: {why}"
    );
    assert_eq!(standing(&pool).await, [true, true, true]);
    let kept: Vec<String> =
        sqlx::query_scalar("SELECT request_id FROM request_receipt ORDER BY request_id")
            .fetch_all(&pool)
            .await
            .expect("the table reads");
    assert_eq!(kept, ["r1", "r2"]);
    store.stop().await;
}

/// An unreadable receipt with its own id and stamp: the log sink is shared by every case
/// of the binary, and a case finds its line by the stamp it planted.
async fn plant_an_unreadable_receipt_stamped(pool: &MySqlPool, id: &str, stamp: &str) {
    sqlx::query(
        "INSERT INTO request_receipt (bot_key, request_id, verb, args_digest, landed, written_at) \
         VALUES ('bot-key-1', ?, 'capture', 'd', '{}', ?)",
    )
    .bind(id)
    .bind(stamp)
    .execute(pool)
    .await
    .expect("an unreadable legacy receipt lands");
}

/// A receipt row whose stamp the 9.3.3 import could not read, so it has no event.
async fn plant_an_unreadable_receipt(pool: &MySqlPool) {
    sqlx::query(
        "INSERT INTO request_receipt (bot_key, request_id, verb, args_digest, landed, receipt, written_at) \
         VALUES ('bot-key-1', 'rbad', 'capture', 'digest-of-rbad', '{}', 'body-of-rbad', 'sometime-lastweek')",
    )
    .execute(pool)
    .await
    .expect("an unreadable legacy receipt lands");
}

/// **A row whose stamp does not parse never blocks the drop, and it is logged.** The
/// 9.3.3 import left such a row out of the log, so no release could ever cover it. The
/// log names its table, its key and its raw stamp before the table is dropped.
#[tokio::test]
async fn an_unreadable_row_does_not_block_the_drops_and_is_logged() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-unreadable").await;
    plant_an_unreadable_receipt(&pool).await;
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    crate::testing::install_store_log_sink();
    run(&pool).await.expect("the drops run");
    assert_eq!(standing(&pool).await, [false, false, false]);
    let log = crate::testing::store_log();
    let line = log
        .lines()
        .find(|line| line.contains("sometime-lastweek"))
        .unwrap_or_else(|| panic!("the raw stamp is logged: {log}"));
    assert!(
        line.contains("request_receipt"),
        "the table is named: {line}"
    );
    for part in ["rbad", "digest-of-rbad", "body-of-rbad", "bot-key-1"] {
        assert!(
            line.contains(part),
            "the whole row is logged, missing {part}: {line}"
        );
    }
    // The row reads back from the table that keeps it, after its own table is gone.
    let kept: (String, String) = sqlx::query_as(
        "SELECT source_key, row_json FROM ledger_rows_unparsed \
         WHERE source_table = 'request_receipt'",
    )
    .fetch_one(&pool)
    .await
    .expect("the row reads back from ledger_rows_unparsed");
    assert_eq!(kept.0, r#"["bot-key-1", "rbad"]"#);
    for part in [
        "rbad",
        "digest-of-rbad",
        "body-of-rbad",
        "sometime-lastweek",
    ] {
        assert!(
            kept.1.contains(part),
            "the copy is whole, missing {part}: {}",
            kept.1
        );
    }
    store.stop().await;
}

/// **The migration makes no Dolt commit.** A schema migration must not write version
/// history: a commit would take every pending change, other migrations' included.
#[tokio::test]
async fn the_drops_make_no_dolt_commit() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-no-commit").await;
    plant_an_unreadable_receipt_stamped(&pool, "rnc", "sometime-nocommit").await;
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    let log =
        || sqlx::query_scalar::<_, String>("SELECT commit_hash FROM dolt_log").fetch_all(&pool);
    let before = log().await.expect("the commit log reads");
    run(&pool).await.expect("the drops run");
    assert_eq!(log().await.expect("the commit log reads"), before);
    store.stop().await;
}

/// **A drop that runs again after a failure leaves one copy of a row.** The first run
/// stopped after the copy was made, so the copy stands beside the source row.
#[tokio::test]
async fn a_second_run_over_a_kept_row_leaves_one_copy() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-rerun").await;
    plant_an_unreadable_receipt_stamped(&pool, "rre", "sometime-rerun").await;
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    let at = MIGRATIONS
        .iter()
        .position(|m| m.version == FIRST_DROP)
        .expect("the first drop ships");
    apply(&pool, &MIGRATIONS[at - 1..at])
        .await
        .expect("the table that keeps the rows is built");
    sqlx::query(
        "INSERT INTO ledger_rows_unparsed (source_table, key_digest, source_key, row_json) \
         SELECT 'request_receipt', SHA2(CAST(JSON_ARRAY(bot_key, request_id) AS CHAR), 256), \
                CAST(JSON_ARRAY(bot_key, request_id) AS CHAR), \
                CAST(JSON_OBJECT('bot_key', bot_key, 'request_id', request_id, 'verb', verb, \
                'args_digest', args_digest, 'landed', landed, 'receipt', receipt, \
                'written_at', written_at) AS CHAR) \
         FROM request_receipt WHERE request_id = 'rre'",
    )
    .execute(&pool)
    .await
    .expect("the first run's copy stands");
    run(&pool).await.expect("the drops run");
    let copies: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ledger_rows_unparsed WHERE source_key LIKE '%rre%'",
    )
    .fetch_one(&pool)
    .await
    .expect("the copies count");
    assert_eq!(copies, 1);
    assert_eq!(standing(&pool).await, [false, false, false]);
    store.stop().await;
}

/// **An unreadable row is not counted, and a readable row with no event still
/// refuses.** The table holds three rows, one unreadable. The log holds one of the
/// two readable receipts, so two rows against one event refuses and drops nothing.
#[tokio::test]
async fn a_readable_row_without_its_event_still_refuses_beside_an_unreadable_one() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-mixed").await;
    plant_an_unreadable_receipt(&pool).await;
    plant_ledger_event(
        &pool,
        "imported-receipt-r1",
        &imported(LegacyRow::RequestReceipt {
            bot_key: ObjectId("bot-key-1".into()),
            request_id: RequestId("r1".into()),
            verb: "capture".into(),
            args_digest: "d".into(),
            landed: "{}".into(),
            receipt: None,
            written_at: at(),
        }),
    )
    .await;
    plant_the_part_and_the_app_attempt(&pool).await;
    let refused = run(&pool).await.expect_err("the drops are refused");
    let MigrateError::Failed { why, .. } = refused;
    assert!(why.contains("request_receipt: 2 rows, 1 events"), "{why}");
    assert_eq!(standing(&pool).await, [true, true, true]);
    store.stop().await;
}

/// **A copy that cannot hold a row refuses the drop, and the source table stands.** The copy
/// table already holds another row under the same key. `INSERT IGNORE` keeps the old row,
/// the read-back finds the new one absent, and the refusal names the table. Nothing is
/// dropped.
#[tokio::test]
async fn a_conflicting_copy_refuses_the_drop_and_keeps_the_table() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-conflict").await;
    plant_an_unreadable_receipt_stamped(&pool, "rcf", "sometime-conflict").await;
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    let at = MIGRATIONS
        .iter()
        .position(|m| m.version == FIRST_DROP)
        .expect("the first drop ships");
    apply(&pool, &MIGRATIONS[at - 1..at])
        .await
        .expect("the table that keeps the rows is built");
    sqlx::query(
        "INSERT INTO ledger_rows_unparsed (source_table, key_digest, source_key, row_json) \
         VALUES ('request_receipt', SHA2('[\"bot-key-1\", \"rcf\"]', 256), \
                 '[\"bot-key-1\", \"rcf\"]', 'another row')",
    )
    .execute(&pool)
    .await
    .expect("a copy under the same key stands");
    let refused = run(&pool).await.expect_err("the drops are refused");
    let MigrateError::Failed { why, .. } = refused;
    assert!(
        why.contains("request_receipt") && why.contains("ledger_rows_unparsed"),
        "{why}"
    );
    assert_eq!(standing(&pool).await, [true, true, true]);
    store.stop().await;
}

/// **A key at the widest the source tables allow is kept whole.** Every character of the
/// bot key and the request id is a quote or a backslash, so the JSON text of the key is
/// far longer than either column, and the copy still lands and reads back.
#[tokio::test]
async fn a_key_full_of_quotes_and_backslashes_is_kept_whole() {
    let (mut store, pool, _scratch) = a_store_holding_legacy_rows("drop-wide-key").await;
    let bot_key = "\"\\".repeat(95) + "\"";
    let request_id = "\\\"".repeat(64);
    assert_eq!((bot_key.len(), request_id.len()), (191, 128));
    sqlx::query(
        "INSERT INTO request_receipt (bot_key, request_id, verb, args_digest, landed, written_at) \
         VALUES (?, ?, 'capture', 'd', '{}', 'sometime-widekey')",
    )
    .bind(&bot_key)
    .bind(&request_id)
    .execute(&pool)
    .await
    .expect("a receipt with the widest key lands");
    plant_receipts(&pool).await;
    plant_the_part_and_the_app_attempt(&pool).await;
    run(&pool).await.expect("the drops run");
    let kept: String = sqlx::query_scalar(
        "SELECT source_key FROM ledger_rows_unparsed WHERE source_table = 'request_receipt'",
    )
    .fetch_one(&pool)
    .await
    .expect("the copy reads back");
    assert!(
        kept.len() > 512,
        "the key is wider than a short column: {}",
        kept.len()
    );
    let parsed: Vec<String> = serde_json::from_str(&kept).expect("the key is JSON");
    assert_eq!(parsed, [bot_key, request_id]);
    store.stop().await;
}
