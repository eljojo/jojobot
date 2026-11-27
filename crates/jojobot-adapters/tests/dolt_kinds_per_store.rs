//! **A store that has not read its kinds yet admits without a second connection.** A caller
//! declares no kind of its own in production, so the per-store kind set this file used to
//! compare across two stores is gone with the kind table.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};

#[tokio::test]
async fn two_dolt_stores_each_see_only_the_kinds_they_declare() {
    use jojobot_adapters::testing::{TestStore, legacy};
    use jojobot_domain::memory::{
        EntityId, MemoryError, NewFact,
        kinds::{self, NotAKind},
        types::Origin,
    };
    // Sabotage: use a process-wide kind roster for admission or the returned
    // known-kind list; the paired other-kind refusals must fail.
    let scratch = Scratch::new("kinds-per-store");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let first_pool = migrated_database(&server, "kindsfirst")
        .await
        .expect("a database of its own");
    let second_pool = migrated_database(&server, "kindssecond")
        .await
        .expect("a second database of its own");
    legacy::seed_kind_row(&first_pool, "sloth", Origin::Declared, &[])
        .await
        .expect("the first historical kind");
    legacy::seed_kind_row(&second_pool, "walrus", Origin::Declared, &[])
        .await
        .expect("the second historical kind");
    legacy::import_claims_now(&first_pool).await;
    legacy::import_claims_now(&second_pool).await;
    let first = TestStore::over_begun_log(
        &first_pool,
        std::sync::Arc::new(DoltMemory::open(first_pool.clone()).journaled()),
    )
    .await;
    let second = TestStore::over_begun_log(
        &second_pool,
        std::sync::Arc::new(DoltMemory::open(second_pool.clone()).journaled()),
    )
    .await;
    let first_kinds = first.reads.declared_kinds().await.expect("the first reads");
    let second_kinds = second
        .reads
        .declared_kinds()
        .await
        .expect("the second reads");
    assert_eq!(
        kinds::standing_in(&first_kinds, "sloth"),
        Ok(()),
        "a store accepts the kind it declared"
    );
    assert_eq!(
        kinds::standing_in(&second_kinds, "walrus"),
        Ok(()),
        "a store accepts the kind it declared"
    );
    for (store_says, own, other) in [
        (
            kinds::standing_in(&first_kinds, "walrus"),
            "sloth",
            "walrus",
        ),
        (
            kinds::standing_in(&second_kinds, "sloth"),
            "walrus",
            "sloth",
        ),
    ] {
        let Err(NotAKind::NotDeclared { token, known }) = store_says else {
            panic!("a store refuses a kind only the other declares: {other}");
        };
        assert_eq!(token, other);
        assert!(
            known.iter().any(|kind| kind == own),
            "the refusal names the store's own kind: {known:?}"
        );
        assert!(
            !known.iter().any(|kind| kind == other),
            "the refusal does not name the other store's kind: {known:?}"
        );
    }
    fn not_declared<T: std::fmt::Debug>(answer: Result<T, MemoryError>) -> bool {
        matches!(answer, Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named"))
    }
    for (store, name, own, other) in [
        (&first, "first", "sloth", "walrus"),
        (&second, "second", "walrus", "sloth"),
    ] {
        let id = |kind: &str| EntityId(format!("{kind}:slow"));
        let claim = |kind: &str| NewFact::about(id(kind), "a claim", jiff::civil::date(2026, 8, 1));
        assert!(
            !not_declared(store.writes.capture(claim(own)).await),
            "{name} admits {own} in a claim"
        );
        assert!(
            not_declared(store.writes.capture(claim(other)).await),
            "{name} refuses {other} in a claim"
        );
        assert!(
            !not_declared(store.writes.archive_entity(&id(own), "done", None).await),
            "{name} admits {own} in an entity write"
        );
        assert!(
            not_declared(store.writes.archive_entity(&id(other), "done", None).await),
            "{name} refuses {other} in an entity write"
        );
        let address = |kind: &str| {
            jojobot_domain::memory::FactAddress::new(
                id(kind),
                jojobot_domain::memory::FactId("f1".into()),
            )
        };
        assert!(
            !not_declared(store.reads.built_on(&address(own)).await),
            "{name} admits {own} in a read"
        );
        assert!(
            not_declared(store.reads.built_on(&address(other)).await),
            "{name} refuses {other} in a read"
        );
    }
    server.stop().await;
}

/// **A store that has not read its kinds yet admits inside its own
/// transaction without asking the pool for a second connection.** A merge opens
/// its transaction first and then checks both handles against the store's kinds.
/// On a pool of one connection a cold read through the pool waits for the
/// connection the transaction holds, so the merge would never finish.
#[tokio::test]
async fn a_cold_store_merges_on_a_pool_of_one_connection() {
    use jojobot_domain::memory::{EntityId, NewEntity};
    use std::time::Duration;

    let scratch = Scratch::new("kinds-cold-merge");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let warm_pool = migrated_database(&server, "kindscold")
        .await
        .expect("a database of its own");
    // Entities are made through a writer that holds the claims State.
    let warm = jojobot_adapters::testing::TestStore::open(&warm_pool)
        .await
        .into_folded();
    let warm_writes = jojobot_domain::log::claims::Writes::over_log(
        warm.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(warm.writer().serial());
    let homer = EntityId("person:homer".to_string());
    let marge = EntityId("person:marge".to_string());
    for handle in [&homer, &marge] {
        warm_writes
            .add_entity(NewEntity::new(handle.clone(), handle.as_str(), "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }

    // The first writer lets go of the log before the second takes it.
    drop(warm_writes);
    drop(warm);
    // The same database, a store that has read nothing, one connection, and the
    // writer the merge is decided over.
    let cold = server
        .database_with("kindscold", 1)
        .await
        .expect("a pool of one connection");
    let writer = jojobot_adapters::testing::TestStore::over(
        &cold,
        std::sync::Arc::new(DoltMemory::open(cold.clone()).journaled()),
    )
    .await
    .into_folded();
    writer.rebuild().await.expect("the image fills");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.writer().serial());
    let merged = tokio::time::timeout(
        Duration::from_secs(60),
        writes.merge(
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
    use jojobot_domain::memory::{EntityId, EntityPatch, NewEntity};
    use std::sync::Arc;
    use std::time::Duration;

    let scratch = Scratch::new("entity-one-connection");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let warm = migrated_database(&server, "entityone")
        .await
        .expect("a database of its own");
    let homer = EntityId("person:homer".to_string());
    let warm_folded = jojobot_adapters::testing::TestStore::open(&warm)
        .await
        .into_folded();
    let warm_writes = jojobot_domain::log::claims::Writes::over_log(
        warm_folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(warm_folded.writer().serial());
    warm_writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");

    drop(warm_writes);
    drop(warm_folded);

    let cold = server
        .database_with("entityone", 1)
        .await
        .expect("a pool of one connection");
    let writer = jojobot_adapters::testing::TestStore::over(
        &cold,
        Arc::new(DoltMemory::open(cold.clone()).journaled()),
    )
    .await
    .into_folded();
    writer.rebuild().await.expect("the image fills");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.writer().serial());
    tokio::time::timeout(Duration::from_secs(60), async {
        writes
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
        writes
            .set_prose(&homer, "A page.", None)
            .await
            .expect("the page is written");
        writes
            .archive_entity(&homer, "filed twice", None)
            .await
            .expect("the archive lands");
        writes
            .restore_entity(&homer, None, None)
            .await
            .expect("the restore lands");
    })
    .await
    .expect("an entity write on one connection finishes");
    server.stop().await;
}
