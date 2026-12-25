use super::*;

/// **A store that holds a compressed snapshot is recorded and restores**: the
/// snapshot is not text, and the recording leaves it out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_store_with_a_binary_snapshot_is_recorded_and_restores() {
    let seed = Scratch::new("binary-dump-seed");
    let body: Vec<u8> = (0..=u8::MAX).cycle().take(4096).collect();
    let mut store = scaling_store(&seed).await;
    sqlx::query(
        "INSERT INTO log_snapshot VALUES
         ('snapshot', 1, 2, 1, 'log', 1, 1, ?, '2026-01-01T00:00:00Z', ?, ?, ?)",
    )
    .bind(vec![0xffu8; 32])
    .bind(vec![0x80u8; 32])
    .bind(body.len() as u64)
    .bind(&body)
    .execute(store.pool())
    .await
    .expect("the snapshot row is written");
    store.stop().await;
    let recording = seed.0.join("recording");
    dump_grown_store(&seed, &recording, "one binary snapshot row");

    let restored = replay_dump("binary-dump-restored", recording.to_str().unwrap()).await;

    let mut store = Dolt::start(&restored.0.join("db"), free_port())
        .await
        .expect("the restored store opens");
    let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM log_snapshot")
        .fetch_one(store.pool())
        .await
        .expect("the restored table reads");
    store.stop().await;
    assert_eq!(held, 0);
}
