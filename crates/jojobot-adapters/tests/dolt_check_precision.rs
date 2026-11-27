//! Legacy forwarding rows retain the survivor's current handle through import.

use jiff::civil::date;
use jojobot_adapters::dolt::{memory::DoltMemory, migrate};
use jojobot_adapters::testing::{TestStore, legacy, shared_database};
use jojobot_domain::memory::{EntityId, NewEntity};

/// A forwarding row can retain the survivor's former handle after a rename.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scan_of_a_merged_thing_serves_the_survivor_under_its_current_handle() {
    // Sabotage: serve the imported merged_into spelling without resolving the
    // survivor's current address; the literal person:nelson assertion must fail.
    let pool = shared_database("precision-scan")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    for (handle, name) in [
        ("bot:sigma", "Sigma"),
        ("person:krusty", "Krusty"),
        ("person:skinner", "Skinner"),
    ] {
        legacy::seed_entity_rows(
            &pool,
            NewEntity::new(EntityId(handle.into()), name, "fixture"),
        )
        .await
        .expect("the historical entity");
    }
    sqlx::query("UPDATE entity_write SET written_at = '2026-09-01T00:00:00Z'")
        .execute(&pool)
        .await
        .expect("the historical creation moments");
    let memory = DoltMemory::open(pool.clone())
        .on_clock(jojobot_domain::clock::Clock::stating(date(2026, 9, 2)));
    memory
        .seed_merge(
            &EntityId("person:skinner".into()),
            &EntityId("person:krusty".into()),
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the historical merge");
    let badge: String = sqlx::query_scalar("SELECT badge FROM entity WHERE id = 'person:krusty'")
        .fetch_one(&pool)
        .await
        .expect("the survivor's identity");
    sqlx::query("INSERT INTO entity_former_handle (former_handle, ordinal, badge, changed_at) VALUES ('person:krusty', 1, ?, '2026-09-03T00:00:00Z')")
        .bind(&badge).execute(&pool).await.expect("the historical rename");
    sqlx::query("UPDATE entity SET id = 'person:nelson' WHERE badge = ?")
        .bind(&badge)
        .execute(&pool)
        .await
        .expect("the current handle");
    sqlx::query("INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, parent, boot, aliases, prose, badge, session) SELECT id, 1, '2026-09-03T00:00:00Z', kind, name, source, crm, parent, boot, '[]', prose, badge, 'run-a' FROM entity WHERE badge = ?")
        .bind(&badge).execute(&pool).await.expect("the renamed snapshot");
    // The forwarding row as a path that did not keep it current left it.
    sqlx::query("UPDATE entity SET merged_into = 'person:krusty' WHERE id = 'person:skinner'")
        .execute(&pool)
        .await
        .expect("the stale forwarding row");
    legacy::import_claims_now(&pool).await;
    let memory = TestStore::over_begun_log(&pool, std::sync::Arc::new(memory.journaled())).await;
    let folded = EntityId("person:skinner".into());
    let listed = memory
        .reads
        .list_entities(None)
        .await
        .expect("the index lists")
        .into_iter()
        .find(|entity| entity.id == folded)
        .expect("the folded thing is listed");
    assert_eq!(
        listed.merged_into.as_ref().map(EntityId::as_str),
        Some("person:nelson"),
        "the index serves the handle the survivor wears now"
    );
    let scanned = memory
        .reads
        .scan_entity(&folded)
        .await
        .expect("the scan answers")
        .and_then(|doc| doc.entity)
        .expect("the scan names the entity");
    assert_eq!(scanned.merged_into, listed.merged_into);
}
