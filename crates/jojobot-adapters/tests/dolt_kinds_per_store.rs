//! **Two real stores in one process each answer for the kinds they declare.**
//! The shared case needs two stores, so it is run here beside the fake's run of
//! the same case: two databases on one server, one process, different kinds.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};

#[tokio::test]
async fn two_dolt_stores_each_see_only_the_kinds_they_declare() {
    let scratch = Scratch::new("kinds-per-store");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let first = DoltMemory::open(
        migrated_database(&server, "kindsfirst")
            .await
            .expect("a database of its own"),
    );
    let second = DoltMemory::open(
        migrated_database(&server, "kindssecond")
            .await
            .expect("a second database of its own"),
    );
    jojobot_domain::memory::testing::contract::two_stores_admit_only_the_kinds_they_declare(
        &first, &second,
    )
    .await;
    jojobot_domain::memory::testing::contract::a_kind_declaration_is_checked_for_shape(&first)
        .await;
    server.stop().await;
}

/// **A store that has not read its kinds yet admits inside its own
/// transaction without asking the pool for a second connection.** A merge opens
/// its transaction first and then checks both handles against the store's kinds.
/// On a pool of one connection a cold read through the pool waits for the
/// connection the transaction holds, so the merge would never finish.
#[tokio::test]
async fn a_cold_store_merges_on_a_pool_of_one_connection() {
    use jojobot_domain::memory::{EntityId, Memory, NewEntity};
    use std::time::Duration;

    let scratch = Scratch::new("kinds-cold-merge");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let warm_pool = migrated_database(&server, "kindscold")
        .await
        .expect("a database of its own");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(warm_pool.clone()))
        .await
        .expect("the kinds are seeded");
    // Entities are made through a writer that holds the claims State.
    let warm = jojobot_adapters::testing::TestStore::open(&warm_pool)
        .await
        .into_folded();
    let homer = EntityId("person:homer".to_string());
    let marge = EntityId("person:marge".to_string());
    for handle in [&homer, &marge] {
        warm.add_entity(NewEntity::new(handle.clone(), handle.as_str(), "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }

    // The first writer lets go of the log before the second takes it.
    drop(warm);
    // The same database, a store that has read nothing, one connection, and the
    // writer the merge is decided over.
    let cold = server
        .database_with("kindscold", 1)
        .await
        .expect("a pool of one connection");
    let writer = jojobot_adapters::fold::Folded::new(std::sync::Arc::new(
        DoltMemory::open(cold).journaled(),
    ));
    writer.rebuild().await.expect("the image fills");
    let merged = tokio::time::timeout(
        Duration::from_secs(60),
        writer.merge(
            &homer,
            &marge,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 2),
            &EntityId("bot:sigma".to_string()),
            Some("run-a"),
        ),
    )
    .await
    .expect("a cold merge on one connection finishes");
    let merged = merged.expect("the fold lands");
    assert_eq!(merged.folded, homer, "the duplicate is the folded side");
    server.stop().await;
}

/// **An entity write is decided over the claims State a writer holds, and the
/// decision reads that State while the write's transaction holds the pool's one
/// connection.** On a pool of one connection each of the four writes finishes:
/// the writer's own log reads do not ask the pool for a second connection.
#[tokio::test]
async fn an_entity_write_on_a_pool_of_one_connection_finishes() {
    use jojobot_adapters::fold::Folded;
    use jojobot_domain::memory::{EntityId, EntityPatch, Memory, NewEntity};
    use std::sync::Arc;
    use std::time::Duration;

    let scratch = Scratch::new("entity-one-connection");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let warm = migrated_database(&server, "entityone")
        .await
        .expect("a database of its own");
    let bare = DoltMemory::open(warm.clone());
    jojobot_domain::memory::kinds::seed(&bare)
        .await
        .expect("the kinds are seeded");
    let homer = EntityId("person:homer".to_string());
    jojobot_adapters::testing::TestStore::open(&warm)
        .await
        .into_folded()
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");

    let cold = server
        .database_with("entityone", 1)
        .await
        .expect("a pool of one connection");
    let writer = Folded::new(Arc::new(DoltMemory::open(cold).journaled()));
    writer.rebuild().await.expect("the image fills");
    tokio::time::timeout(Duration::from_secs(60), async {
        writer
            .update_entity(
                &homer,
                EntityPatch {
                    name: Some("Homer J".into()),
                    ..Default::default()
                },
            )
            .await
            .expect("the edit answers")
            .written()
            .expect("nothing blocks it");
        writer
            .set_prose(&homer, "A page.", None)
            .await
            .expect("the page is written");
        writer
            .archive_entity(&homer, "filed twice", None)
            .await
            .expect("the archive lands");
        writer
            .restore_entity(&homer, None, None)
            .await
            .expect("the restore lands");
    })
    .await
    .expect("an entity write on one connection finishes");
    server.stop().await;
}
