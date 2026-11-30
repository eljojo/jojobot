use super::*;
use jojobot_domain::log::sessions::SessionEvent;
use jojobot_domain::log::{Position, SealedBatch};

async fn writer(pool: &sqlx::MySqlPool) -> Writer {
    let writer = Writer::default();
    crate::claims_import::begin_a_fresh_log(
        &writer,
        pool,
        &Default::default(),
        Timestamp::UNIX_EPOCH,
    )
    .await
    .unwrap();
    writer.open_ledgers(pool).await.unwrap();
    writer
}

async fn batches(writer: &Writer, pool: &sqlx::MySqlPool) -> Vec<SealedBatch> {
    let owner = writer.clone();
    let pool = pool.clone();
    writer
        .run(async move {
            owner
                .shared_log(&pool)
                .read_from(Position::default(), 256)
                .await
                .unwrap()
        })
        .await
}

#[tokio::test]
async fn session_import_activation_records_empty_baselines_once_with_a_durable_marker() {
    let pool = crate::testing::shared_database("session_import_activation")
        .await
        .unwrap();
    super::super::tests::remove_tables(&pool).await;
    let writer = writer(&pool).await;
    assert!(!sessions_import_done(&writer, &pool).await.unwrap());
    assert!(require_sessions_import(&State::default()).is_err());
    assert_eq!(
        import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::Done { events: 1 }
    );
    assert!(sessions_import_done(&writer, &pool).await.unwrap());
    let log = batches(&writer, &pool).await;
    let imported: Vec<_> = log
        .iter()
        .filter(|batch| batch.header().batch_id.0.starts_with("sessions-import-v1:"))
        .collect();
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].header().batch_id.0, "sessions-import-v1:0");
    assert_eq!(imported[0].members().len(), 1);
    let bytes = &imported[0].members()[0];
    let value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(value["event_kind"], "SessionsSessionsImportCompleted");
    assert_eq!(value["meaning_version"], 1);
    let event = crate::family_codec::decode_own::<SessionEvent>(bytes)
        .unwrap()
        .unwrap();
    assert_eq!(event.payload, SessionEvent::SessionsImportCompleted);
    let state = State::replay([&event.payload]).unwrap();
    require_sessions_import(&state).unwrap();
    // A completed import must not read a new, incompatible legacy table.
    sqlx::query("CREATE TABLE session (id VARCHAR(64) PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
    assert_eq!(batches(&writer, &pool).await, log);
}

async fn counted_pool(name: &str) -> (sqlx::MySqlPool, Writer) {
    use jojobot_domain::session::Sessions;
    let pool = crate::testing::shared_database(name).await.unwrap();
    let writer = writer(&pool).await;
    let legacy =
        crate::dolt::sessions::DoltSessions::open(pool.clone()).with_writer(writer.clone());
    for index in 0..300 {
        legacy
            .count_call(&jojobot_domain::usage::CallKey {
                bot: None,
                run: None,
                day: jiff::civil::date(2026, 1, 1),
                verb: format!("alpha{index}"),
                outcome: jojobot_domain::usage::CallOutcome::Landed,
            })
            .await
            .unwrap();
    }
    (pool, writer)
}

#[tokio::test]
async fn session_import_activation_bounds_batches_without_doubling_counts_on_retry() {
    let (pool, writer) = counted_pool("session_import_batches").await;
    assert_eq!(
        import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::Done { events: 301 }
    );
    let log = batches(&writer, &pool).await;
    let imported: Vec<_> = log
        .iter()
        .filter(|batch| batch.header().batch_id.0.starts_with("sessions-import-v1:"))
        .collect();
    assert_eq!(
        imported
            .iter()
            .map(|batch| batch.members().len())
            .collect::<Vec<_>>(),
        [256, 45]
    );
    assert_eq!(imported[0].header().batch_id.0, "sessions-import-v1:0");
    assert_eq!(imported[1].header().batch_id.0, "sessions-import-v1:1");
    let events = imported
        .iter()
        .flat_map(|batch| batch.members())
        .map(|bytes| {
            crate::family_codec::decode_own::<SessionEvent>(bytes)
                .unwrap()
                .unwrap()
                .payload
        })
        .collect::<Vec<_>>();
    let state = State::replay(&events).unwrap();
    assert_eq!(
        jojobot_domain::log::sessions::call_counts(&state)
            .unwrap()
            .iter()
            .map(|count| count.count)
            .sum::<u64>(),
        300
    );
    assert_eq!(
        import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::AlreadyDone
    );
    assert_eq!(batches(&writer, &pool).await, log);
}

#[tokio::test]
async fn session_import_activation_rolls_back_after_the_second_staged_batch() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let (pool, writer) = counted_pool("session_import_rollback").await;
    let before = batches(&writer, &pool).await;
    let seen = Arc::new(AtomicUsize::new(0));
    let error = FAIL_AFTER_BATCH
        .scope(
            (2, seen.clone()),
            import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, ImportError::Row(_)));
    assert_eq!(seen.load(Ordering::SeqCst), 2);
    assert_eq!(
        batches(&writer, &pool).await,
        before,
        "no staged data survives a failed import"
    );
    assert!(!sessions_import_done(&writer, &pool).await.unwrap());
    assert_eq!(
        import_sessions_once(&writer, &pool, &[], &[], Timestamp::UNIX_EPOCH)
            .await
            .unwrap(),
        ImportOutcome::Done { events: 301 }
    );
    assert!(sessions_import_done(&writer, &pool).await.unwrap());
    let log = batches(&writer, &pool).await;
    let imported: Vec<_> = log
        .iter()
        .filter(|batch| batch.header().batch_id.0.starts_with("sessions-import-v1:"))
        .collect();
    assert_eq!(
        imported
            .iter()
            .map(|batch| batch.members().len())
            .collect::<Vec<_>>(),
        [256, 45]
    );
    let events = imported
        .iter()
        .flat_map(|batch| batch.members())
        .map(|bytes| {
            crate::family_codec::decode_own::<SessionEvent>(bytes)
                .unwrap()
                .unwrap()
                .payload
        })
        .collect::<Vec<_>>();
    let state = State::replay(&events).unwrap();
    assert_eq!(
        jojobot_domain::log::sessions::call_counts(&state)
            .unwrap()
            .iter()
            .map(|count| count.count)
            .sum::<u64>(),
        300
    );
}
