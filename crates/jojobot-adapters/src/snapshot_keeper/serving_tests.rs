use super::ServingSnapshots;
use crate::dolt_log::DoltLog;
use crate::testing::{Scratch, free_port, migrated_database, start_unhurried};
use crate::writer::Writer;
use jojobot_domain::log::LogStore;

/// **A boot replaces a refused snapshot from its replayed State.** It
/// credits that publication, so a quiet shutdown leaves it alone. The
/// next boot restores the replacement.
#[tokio::test]
async fn a_refused_stored_snapshot_is_replaced_by_boot_and_credited_to_its_snapshots() {
    let scratch = Scratch::new("serving-refused-snapshot");
    let mut server = start_unhurried(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    let writer = Writer::default();
    writer.open_ledgers(&pool).await.unwrap();
    let snapshots = ServingSnapshots::of(&writer).expect("the log is open");
    let head = snapshots.seam.applied().expect("the log holds a head");
    snapshots.after_import().await;
    drop(snapshots);
    writer.drain().await;
    drop(writer);

    let garbage = b"not a state".to_vec();
    sqlx::query("UPDATE log_snapshot SET body = ?")
        .bind(garbage.clone())
        .execute(&pool)
        .await
        .unwrap();

    let writer = Writer::default();
    writer.open_ledgers(&pool).await.unwrap();
    let snapshots = ServingSnapshots::of(&writer).expect("the log is open");
    let replayed = DoltLog::unread(pool.clone())
        .load_snapshot()
        .await
        .unwrap()
        .expect("the boot published its replay");
    assert_ne!(
        replayed.blob, garbage,
        "the boot replaced the refused snapshot"
    );
    assert_eq!(replayed.covered_position, head);
    assert_eq!(
        snapshots.covered(),
        head,
        "the snapshots credit the boot publication"
    );
    snapshots.shutdown().await;
    let stored = DoltLog::unread(pool.clone())
        .load_snapshot()
        .await
        .unwrap()
        .expect("the boot snapshot remains stored");
    assert_eq!(stored, replayed, "a quiet log publishes no second snapshot");
    drop(snapshots);
    writer.drain().await;
    drop(writer);

    let writer = Writer::default();
    writer.open_ledgers(&pool).await.unwrap();
    let snapshots = ServingSnapshots::of(&writer).expect("the log is open");
    assert_eq!(snapshots.covered(), head, "the next boot restores from it");
    drop(snapshots);
    writer.drain().await;
    server.stop().await;
}
