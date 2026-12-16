//! The two stored forms of a batch, and the boundary checksum read beside the positions.
use super::*;
use crate::testing::{Scratch, free_port, migrated_database};

/// **A legacy row, as the encoder before the second form wrote it.** The bytes are the JSON
/// that encoder emitted for [`golden_batch`]: the checksum and each member are arrays of
/// numbers. A row written then must decode to this batch for as long as a store holds one
/// (rule 677).
const GOLDEN_LEGACY: &str = r#"["batch-alpha",4,"1970-01-01T00:00:00Z",1,[235,136,40,88,117,166,51,26,166,97,0,214,103,103,14,235,207,250,224,39,160,88,23,27,134,241,1,52,90,157,179,151],[[123,125],[0,255,128]]]"#;

/// Both members are valid UTF-8 JSON text once the second is replaced; the golden's second
/// member is not text, which is why the legacy form is the only one that can hold it.
fn golden_batch() -> SealedBatch {
    SealedBatch::seal(
        BatchId("batch-alpha".into()),
        Position(4),
        jiff::Timestamp::UNIX_EPOCH,
        1,
        vec![b"{}".to_vec(), vec![0, 255, 128]],
    )
    .unwrap()
}

fn text_batch(id: &str, after: u64) -> SealedBatch {
    SealedBatch::seal(
        BatchId(id.into()),
        Position(after),
        jiff::Timestamp::UNIX_EPOCH,
        1,
        vec![br#"{"a":[1,2]}"#.to_vec(), b"null".to_vec()],
    )
    .unwrap()
}

#[test]
fn a_legacy_row_decodes_to_the_batch_the_old_encoder_wrote_it_from() {
    assert_eq!(
        StoredBatch::decode(GOLDEN_LEGACY.as_bytes()).unwrap(),
        golden_batch()
    );
}

#[test]
fn a_member_is_stored_as_a_json_string_and_reads_back_as_the_batch() {
    let batch = text_batch("batch-beta", 0);
    let stored: serde_json::Value =
        serde_json::from_slice(&StoredBatch::encode(&batch).unwrap()).unwrap();
    assert_eq!(stored[5], serde_json::json!([r#"{"a":[1,2]}"#, "null"]));
    assert_eq!(
        StoredBatch::decode(&StoredBatch::encode(&batch).unwrap()).unwrap(),
        batch
    );
}

#[test]
fn a_member_that_is_not_utf8_is_refused_when_a_batch_is_written() {
    assert!(StoredBatch::encode(&golden_batch()).is_err());
}

#[test]
fn a_changed_member_fails_the_checksum_in_either_form() {
    let mut stored: serde_json::Value =
        serde_json::from_slice(&StoredBatch::encode(&text_batch("batch-beta", 0)).unwrap())
            .unwrap();
    stored[5][1] = serde_json::json!("nulL");
    assert!(StoredBatch::decode(&serde_json::to_vec(&stored).unwrap()).is_err());
    let mut legacy: serde_json::Value = serde_json::from_str(GOLDEN_LEGACY).unwrap();
    legacy[5][0][0] = serde_json::json!(124);
    assert!(StoredBatch::decode(&serde_json::to_vec(&legacy).unwrap()).is_err());
}

#[test]
fn a_checksum_column_round_trips_and_refuses_what_is_not_64_hex_digits() {
    let checksum = golden_batch().header().checksum;
    let text = checksum_text(&checksum);
    assert_eq!(text.len(), 64);
    assert_eq!(checksum_of_text(&text).unwrap(), checksum);
    assert!(checksum_of_text(&text[1..]).is_err());
    assert!(checksum_of_text(&text.replace('e', "z")).is_err());
}

async fn stage_one(pool: &MySqlPool, log: &DoltLog, head: u64, batch: &SealedBatch) {
    let mut tx = pool.begin().await.unwrap();
    let staged = log.stage(&mut tx, Position(head), batch).await.unwrap();
    tx.commit().await.unwrap();
    staged.committed();
}

/// **The boundary checksum of a row written in the new form is answered by its columns.** The
/// row's payload is then made unreadable: a whole read of it fails and the checksum still
/// answers, so no payload was read. A legacy row (no checksum column) answers through the whole
/// read, and the same call gives the same checksum for both. A position where no batch ends
/// answers none.
#[tokio::test]
async fn the_checksum_ending_at_a_position_is_read_from_its_column_and_from_a_legacy_row() {
    let scratch = Scratch::new("log-checksum-column");
    let mut server = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    let log = DoltLog::standalone(pool.clone()).await.unwrap();
    let legacy = text_batch("batch-legacy", 0);
    let current = text_batch("batch-current", legacy.range().last.0);
    // The legacy row: the old statement, which names no checksum column, and the old payload.
    let members: Vec<Vec<u8>> = legacy.members().to_vec();
    let old_payload = serde_json::to_vec(&serde_json::json!([
        legacy.header().batch_id.0,
        legacy.header().expected_previous_position,
        legacy.header().append_time_utc,
        legacy.header().representation_version,
        legacy.header().checksum,
        members
    ]))
    .unwrap();
    sqlx::query(
        "INSERT INTO event_log (slot, first_position, last_position, payload) VALUES (?, ?, ?, ?)",
    )
    .bind(DoltLog::slot_of(&legacy))
    .bind(legacy.range().first.0)
    .bind(legacy.range().last.0)
    .bind(old_payload)
    .execute(&pool)
    .await
    .unwrap();
    // The row went in beneath the log, so the log reads its tail again, as a restart would.
    log.settle(&mut pool.acquire().await.unwrap())
        .await
        .unwrap();
    stage_one(&pool, &log, legacy.range().last.0, &current).await;
    let stored: Option<String> =
        sqlx::query_scalar("SELECT checksum FROM event_log WHERE slot = ?")
            .bind(DoltLog::slot_of(&current))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, Some(checksum_text(&current.header().checksum)));
    let stored_legacy: Option<String> =
        sqlx::query_scalar("SELECT checksum FROM event_log WHERE slot = ?")
            .bind(DoltLog::slot_of(&legacy))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_legacy, None);

    sqlx::query("UPDATE event_log SET payload = 'unreadable' WHERE slot = ?")
        .bind(DoltLog::slot_of(&current))
        .execute(&pool)
        .await
        .unwrap();
    assert!(log.read_from(legacy.range().last, 1).await.is_err());
    assert_eq!(
        log.checksum_ending_at(current.range().last).await.unwrap(),
        Some(current.header().checksum),
        "a new row answers without its payload"
    );
    assert_eq!(
        log.checksum_ending_at(legacy.range().last).await.unwrap(),
        Some(legacy.header().checksum),
        "a legacy row answers through the whole read"
    );
    assert_eq!(
        log.checksum_ending_at(Position(1)).await.unwrap(),
        None,
        "no batch ends inside another"
    );
    assert_eq!(log.checksum_ending_at(Position(0)).await.unwrap(), None);
    server.stop().await;
}
