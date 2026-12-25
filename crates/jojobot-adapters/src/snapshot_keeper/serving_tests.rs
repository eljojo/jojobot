use crate::dolt::Dolt;
use crate::dolt_log::DoltLog;
use crate::testing::{Scratch, free_port, migrated_database, start_unhurried};
use crate::writer::Writer;
use jojobot_domain::log::LogStore;
use jojobot_domain::log::Position;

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
    let (teachings, snapshots) = crate::teaching_log::serving_kept(&pool, writer.clone())
        .await
        .unwrap();
    let head = snapshots.seam.applied().expect("the log holds a head");
    snapshots.after_import().await;
    drop((teachings, snapshots));
    writer.drain().await;
    drop(writer);

    let garbage = b"not a state".to_vec();
    sqlx::query("UPDATE log_snapshot SET body = ?")
        .bind(garbage.clone())
        .execute(&pool)
        .await
        .unwrap();

    let writer = Writer::default();
    let (teachings, snapshots) = crate::teaching_log::serving_kept(&pool, writer.clone())
        .await
        .unwrap();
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
    drop((teachings, snapshots));
    writer.drain().await;
    drop(writer);

    let writer = Writer::default();
    let (teachings, snapshots) = crate::teaching_log::serving_kept(&pool, writer.clone())
        .await
        .unwrap();
    assert_eq!(snapshots.covered(), head, "the next boot restores from it");
    drop((teachings, snapshots));
    writer.drain().await;
    server.stop().await;
}
