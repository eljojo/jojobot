//! **A merge made before events were kept reads as it always did** (card 2248).
//!
//! The event table is new. A store that holds merges made by the code before it
//! has no row for them, and an address into such a merge gets the answer it got
//! then: the thing it names was merged away. Paired with the merge made now,
//! whose address resolves, in the same store.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{free_port, migrated_database};
use jojobot_domain::memory::{EntityId, FactAddress, MemoryError, NewEntity, NewFact, Provenance};

use jojobot_adapters::testing::Scratch;

async fn answered(pool: &sqlx::MySqlPool) -> i64 {
    let (_, count): (String, String) = sqlx::query_as("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(pool)
        .await
        .expect("the server counts its statements");
    count.parse().expect("a count")
}

async fn thing(pool: &sqlx::MySqlPool, handle: &str, name: &str) -> EntityId {
    let id = EntityId(handle.to_string());
    jojobot_adapters::testing::legacy::seed_entity_rows(
        pool,
        NewEntity::new(id.clone(), name, "fixture"),
    )
    .await
    .expect("legacy entity rows");
    id
}

async fn say(memory: &DoltMemory, about: &EntityId, what: &str) -> FactAddress {
    let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    memory
        .seed_capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked")
        .address()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_made_before_events_were_kept_reads_as_it_always_did() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-merge-event");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let _scratch = Scratch(dir.clone());
    let mut server = Dolt::start(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "merge_event")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    // **The rows are written before the claims import**, as a store from before the
    // merge event was kept holds them, and the import is what puts them in the log.
    let rows = DoltMemory::open(pool.clone());

    // Two merges: one made now, one made "before events were kept" — its event
    // rows are taken out after the fact, the shape a store from the older code
    // is in.
    let old_survivor = thing(&pool, "person:krusty", "Krusty").await;
    let old_folded = thing(&pool, "person:skinner", "Skinner").await;
    let new_survivor = thing(&pool, "person:homer", "Homer").await;
    let new_folded = thing(&pool, "person:apu", "Apu").await;
    let old_claim = say(&rows, &old_folded, "plays the saxophone").await;
    let new_claim = say(&rows, &new_folded, "sucks a pacifier").await;
    for (gone, kept) in [(&old_folded, &old_survivor), (&new_folded, &new_survivor)] {
        rows.seed_merge(
            gone,
            kept,
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            Some("run-a"),
        )
        .await
        .expect("the fold lands");
    }
    // The older code moved the folded thing's claim rows onto the survivor as it
    // merged, so the rows move before the event is taken out.
    for table_and_id in [("fact", "id"), ("fact_write", "fact_id")] {
        let (table, id) = table_and_id;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} t JOIN merge_event m
               ON m.folded = t.entity AND m.folded_id = t.{id} AND m.ordinal > 0
             SET t.entity = m.survivor, t.{id} = m.survivor_id
             WHERE m.folded = (SELECT badge FROM entity WHERE id = 'person:skinner')"
        )))
        .execute(&pool)
        .await
        .expect("the older merge's rows are moved");
    }
    sqlx::query("DELETE FROM merge_event WHERE folded = (SELECT badge FROM entity WHERE id = 'person:skinner')")
        .execute(&pool)
        .await
        .expect("the old merge's event is taken out");

    // The start imports the rows and fills the fold, as a boot does.
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let folded = jojobot_adapters::testing::TestStore::over(&pool, store.clone())
        .await
        .into_folded();
    folded.rebuild().await.expect("the fold loads");

    // **The import writes an event for each merge**, so the merge made before events
    // were kept has one too, with no moment and no claims to place; the merge made
    // now holds the claim it moved.
    let events = folded
        .reads()
        .merge_events(None)
        .await
        .expect("events read");
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(
        events
            .iter()
            .any(|event| event.folded == old_folded && event.claims.is_empty()),
        "the older merge's event places no claim: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event.folded == new_folded && event.claims.len() == 1),
        "the merge made now holds its claim: {events:?}"
    );
    // The merge made now: an address that resolves.
    assert!(
        folded
            .reads()
            .moved_address(&new_claim)
            .await
            .expect("reads")
            .is_some(),
        "the address from before the merge resolves"
    );
    assert!(
        folded.reads().claim_history(&new_claim).await.is_ok(),
        "and reads its claim's history through the fold"
    );

    // The merge made before: no claim placed, and the old answer.
    assert_eq!(
        folded
            .reads()
            .moved_address(&old_claim)
            .await
            .expect("reads"),
        None
    );
    assert!(
        matches!(
            folded.reads().claim_history(&old_claim).await,
            Err(MemoryError::AlreadyMerged { .. })
        ),
        "an address into a merge with no event says the thing was merged away"
    );
    let store = jojobot_adapters::testing::TestStore::over(&pool, store).await;
    assert!(
        matches!(
            store.reads.claim_history(&old_claim).await,
            Err(MemoryError::AlreadyMerged { .. })
        ),
        "and so does the store"
    );
    server.stop().await;
}

/// **The writes of a claim a survivor cannot serve are read from the image over
/// the real store.** A claim lands under the folded key after the merge, so the
/// event lists no id for it. The fold reads it again at a start, names it as
/// unmapped, and holds its chain: asking for the address then makes no call to
/// the store, and the answer is the one the store gives. Paired with the claim
/// the event does map, which reads through the fold as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_writes_of_an_unmapped_claim_are_read_from_the_image_over_the_real_store() {
    let dir = jojobot_adapters::testing::scratch_path("jojobot-unmapped-image");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let _scratch = Scratch(dir.clone());
    let mut server = Dolt::start(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "unmapped_image")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    // **The rows are written before the claims import**, as a store from before the
    // merge event was kept holds them, and the import is what puts them in the log.
    let rows = DoltMemory::open(pool.clone());
    let survivor = thing(&pool, "person:krusty", "Krusty").await;
    let gone = thing(&pool, "person:skinner", "Skinner").await;
    let mapped = say(&rows, &gone, "plays the saxophone").await;
    rows.seed_merge(
        &gone,
        &survivor,
        Some("filed twice"),
        date(2026, 9, 2),
        &EntityId("bot:sigma".into()),
        Some("run-a"),
    )
    .await
    .expect("the fold lands");

    // A claim lands under the folded key past the merge: the event holds no id
    // for it.
    let folded_key: String =
        sqlx::query_scalar("SELECT badge FROM entity WHERE id = 'person:skinner'")
            .fetch_one(&pool)
            .await
            .expect("the folded thing has a key");
    for statement in [
        "INSERT INTO fact (entity, id, content, provenance, status, recorded_at)
         VALUES (?, 'f9', 'a stray claim', 'inference', 'active', '2026-09-03')",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, recorded_at, refs, stands_for)
         VALUES (?, 'f9', 1, 'a stray claim', 'inference', 'active', '2026-09-03', '[]', '[]')",
    ] {
        sqlx::query(statement)
            .bind(&folded_key)
            .execute(&pool)
            .await
            .expect("the stray claim lands");
    }
    let stray = FactAddress::new(gone.clone(), jojobot_domain::memory::FactId("f9".into()));

    // The start imports the rows and fills the fold, as a boot does.
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let folded = jojobot_adapters::testing::TestStore::over(&pool, store.clone())
        .await
        .into_folded();
    folded.rebuild().await.expect("the fold loads");
    assert_eq!(
        folded
            .reads()
            .unmapped_claims(&survivor)
            .await
            .expect("reads")
            .iter()
            .map(|claim| claim.address.clone())
            .collect::<Vec<_>>(),
        vec![stray.clone()],
        "the survivor names the stray claim, so the case reaches the branch"
    );

    let before = answered(&pool).await;
    let from_image = folded
        .reads()
        .claim_history(&stray)
        .await
        .expect("the address reads");
    let statements = answered(&pool).await - before - 1;
    assert_eq!(
        statements, 0,
        "the writes of an unmapped claim reached the store: {statements} statements"
    );
    // **An imported write's empty lists read as not kept in the image.** The row holds
    // `[]` for each list, and the import carries a row's list as the log's list: the
    // log cannot tell it from a write kept before the store recorded lists, so the
    // image serves it as `None`, where the rows serve `Some` of an empty list.
    let mut from_store = vec![jojobot_domain::memory::ClaimWrite {
        ordinal: 1,
        written_at: None,
        session: None,
        bot: None,
        content: "a stray claim".into(),
        details: None,
        provenance: Provenance::Inference,
        standing: jojobot_domain::memory::Standing::Open,
        status: jojobot_domain::memory::FactStatus::Active,
        recorded_at: date(2026, 9, 3),
        happened_at: None,
        happened_through: None,
        edge: None,
        derived_from: None,
        stale_after: None,
        receipt: None,
        app_stamp: None,
        refs: Some(Vec::new()),
        stands_for: Some(Vec::new()),
    }];
    for write in &mut from_store {
        write.refs = write.refs.take().filter(|list| !list.is_empty());
        write.stands_for = write.stands_for.take().filter(|list| !list.is_empty());
    }
    assert_eq!(
        from_image, from_store,
        "the image answers what the store answers, an imported empty list read as not kept"
    );
    assert_eq!(from_image.len(), 1, "the claim has its one write");

    // The positive half: the claim the event maps still reads through the fold.
    assert!(
        folded.reads().claim_history(&mapped).await.is_ok(),
        "a claim the event maps is unaffected"
    );
    server.stop().await;
}
