//! **A boot over a store that holds a snapshot reads no batch the snapshot covers.** A
//! covered batch is made unreadable; the boot must stand on the snapshot and its tail. The
//! same store with the snapshot removed must refuse, which proves the batch is still read
//! by a full replay. The store holds the claims, mail and session imports, as a store a
//! build of this line has already served does.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use jojobot_adapters::dolt::{Dolt, migrate};
use jojobot_adapters::log_snapshot::take_snapshot;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_adapters::writer_log::WriterLog;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

/// The decoder's own word for where a payload stopped parsing ("expected value at line
/// 1 column 1"): only a batch that cannot be decoded puts it in the boot's error.
const NEEDLE: &str = "column";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_boot_uses_its_snapshot_without_replaying_the_covered_prefix() {
    let scratch = Scratch::new("jojobot-boot-covered-prefix");
    let port = free_port();
    let mut seeding = Dolt::start(&scratch.0, port).await.expect("the store");
    migrate::run(seeding.pool()).await.expect("the schema");
    let fixture = jojobot_adapters::testing::TestStore::open(seeding.pool()).await;
    // The test store imports mail; a served store holds the session import too.
    let known = fixture
        .reads
        .list_entities(None)
        .await
        .expect("the session owners read");
    let former = fixture
        .reads
        .former_handles()
        .await
        .expect("the former handles read");
    jojobot_adapters::session_import::import_sessions_once(
        &fixture.writer(),
        seeding.pool(),
        &known,
        &former,
        jiff::Timestamp::now(),
    )
    .await
    .expect("the session family activates");
    let home = EntityId("thing:kettle".into());
    fixture
        .writes
        .add_entity(NewEntity::new(home.clone(), "Kettle", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let page = jojobot_adapters::testing::claims_import_page_size();
    let count = page + 44;
    for index in 0..count {
        fixture
            .writes
            .capture(NewFact::about(
                home.clone(),
                format!("prefix {index}"),
                jiff::civil::date(2026, 9, 1),
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let log = WriterLog::open(seeding.pool().clone(), fixture.writer())
        .await
        .expect("the log");
    let covered = take_snapshot(&log, jiff::Timestamp::now())
        .await
        .expect("the snapshot");
    drop(log);
    fixture.writer().drain().await;
    drop(fixture);
    // Import detection reads its first page. A covered batch beyond that
    // page and before the snapshot boundary is observable only to a prefix replay.
    let (slot, end): (String, u64) = sqlx::query_as(
        "SELECT slot, last_position FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position LIMIT 1 OFFSET ?",
    ).bind((page + 24) as u64).fetch_one(seeding.pool()).await.expect("a covered middle batch");
    assert!(end < covered.0);
    sqlx::query("UPDATE event_log SET payload = ? WHERE slot = ?")
        .bind(b"unreadable covered batch".as_slice())
        .bind(&slot)
        .execute(seeding.pool())
        .await
        .expect("the prefix probe lands");
    seeding.stop().await;

    let booted = jojobot::wiring::boot_store(&scratch.0, port, Clock::Real)
        .await
        .expect("the full boot uses the snapshot rather than the unreadable prefix");
    let claims = booted
        .reads
        .recall(&home)
        .await
        .expect("the snapshot's claims read");
    assert_eq!(
        claims
            .iter()
            .filter(|claim| claim.content.starts_with("prefix "))
            .count(),
        count
    );
    // The same prefix must be unreadable when no snapshot can answer for it.
    sqlx::query("DELETE FROM log_snapshot")
        .execute(booted.store.pool())
        .await
        .expect("the snapshot is removed");
    let mut store = booted.store;
    store.stop().await;
    match jojobot::wiring::boot_store(&scratch.0, port, Clock::Real).await {
        // A boot that failed for another reason, a port or a store that did not come
        // up, must not pass as this refusal: the cause names the undecodable batch.
        Err(error) => {
            let cause = format!("{error:#}");
            assert!(cause.contains(NEEDLE), "{cause}");
        }
        Ok(booted) => {
            let mut store = booted.store;
            store.stop().await;
            panic!("a full replay must notice the unreadable covered batch");
        }
    }
}
