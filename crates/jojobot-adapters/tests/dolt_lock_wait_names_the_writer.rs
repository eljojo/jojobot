//! **A write that gives up waiting for the log's single-writer lock says another
//! writer holds the log.**
//!
//! One server instance is the only writer of the log. A second writer over the same
//! store waits for the lock the first one keeps, and gives up. What the caller read
//! then was "the memory store could not be reached", the sentence for a store that
//! cannot be talked to at all, which sends a reader looking at the wrong thing.
//!
//! The first writer here is the one the claims import used and a test kept alive.

use std::sync::Arc;

use jiff::Timestamp;
use jojobot_adapters::claims_import::{ClaimsImportError, import_claims_once};
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::{Dolt, migrate};
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};

/// A journaled stack over the store: the fold over a store that writes through the
/// log. The build supplies nothing here, so the layer over the fold has nothing to lay
/// on and is left out.
fn stack(pool: &sqlx::MySqlPool) -> Folded {
    Folded::new(Arc::new(
        DoltMemory::open(pool.clone())
            .journaled()
            .knowing(Provisions::default()),
    ))
}

async fn add(folded: &Folded, pool: &sqlx::MySqlPool, handle: &str) -> Result<(), MemoryError> {
    let writer = folded.writer();
    writer
        .open_ledgers(pool)
        .await
        .map_err(|error| MemoryError::Store(error.to_string()))?;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    jojobot_domain::log::claims::job::within(
        jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator),
        writes.add_entity(NewEntity::new(
            EntityId(handle.to_string()),
            "A name",
            "fixture",
        )),
    )
    .await
    .map(|_| ())
}

/// A store whose log is held: the first writer imported and is kept, so it holds the
/// log's lock. The scratch directory and the server go back so they outlive the case.
async fn a_held_log(name: &str) -> (Scratch, Dolt, sqlx::MySqlPool, Writer) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, &name.replace('-', ""))
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");

    // The boot declares the shipped kinds in the State once the log begins, and the
    // writer that does it lets the lock go.
    {
        let beginning = Writer::default();
        import_claims_once(
            &beginning,
            &pool,
            &Provisions::default(),
            Timestamp::from_second(1_800_000_000).expect("a moment"),
        )
        .await
        .expect("the import");
        beginning.drain().await;
    }
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log(&pool).await;

    // The first writer imports and is kept: it holds the log's lock.
    let first = Writer::default();
    import_claims_once(
        &first,
        &pool,
        &Provisions::default(),
        Timestamp::from_second(1_800_000_000).expect("a moment"),
    )
    .await
    .expect("the import");
    first.drain().await;

    (scratch, server, pool, first)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_journaled_write_beside_a_held_log_says_another_writer_holds_it() {
    let (_scratch, mut server, pool, first) = a_held_log("lock-wait-names-the-writer").await;

    let refused = add(&stack(&pool), &pool, "person:homer").await;
    match &refused {
        Err(MemoryError::Store(said)) => {
            assert!(
                said.contains("another writer holds the log"),
                "the sentence names the other writer: {said}"
            );
            assert!(
                !said.contains("could not be reached"),
                "and is not the sentence for a store that cannot be reached: {said}"
            );
        }
        other => panic!("a second writer beside a held log is refused as a store error: {other:?}"),
    }

    // The pair: the lock is the cause. Once the first writer is gone, a fresh stack
    // writes.
    drop(first);
    add(&stack(&pool), &pool, "person:marge")
        .await
        .expect("the write lands once no other writer holds the log");

    server.stop().await;
}

/// **The import a second server starts with says the same.** It opens its first
/// transaction inside the writer's job, where the error is the pool's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claims_import_beside_a_held_log_says_another_writer_holds_it() {
    let (_scratch, mut server, pool, first) = a_held_log("lock-wait-names-the-import").await;

    let second = Writer::default();
    let refused = import_claims_once(
        &second,
        &pool,
        &Provisions::default(),
        Timestamp::from_second(1_800_000_001).expect("a moment"),
    )
    .await;
    match &refused {
        Err(ClaimsImportError::Store(said)) => {
            assert!(
                said.contains("another writer holds the log"),
                "the sentence names the other writer: {said}"
            );
        }
        other => panic!("an import beside a held log is refused as a store error: {other:?}"),
    }

    drop(first);
    server.stop().await;
}

/// **So does the seam the supply-list reconcile plans over.** The reconcile reads the
/// State its writer's seam holds, and opening that seam reads the log, so a second
/// server beside a held log is refused there, before the reconcile reaches a
/// transaction of its own, and the refusal names the other writer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seam_beside_a_held_log_says_another_writer_holds_it() {
    let (_scratch, mut server, pool, first) = a_held_log("lock-wait-names-the-seam").await;

    let second = Writer::default();
    let refused = second.open_ledgers(&pool).await;
    match &refused {
        Err(said) => {
            assert!(
                said.to_string().contains("another writer holds the log"),
                "the sentence names the other writer: {said}"
            );
        }
        Ok(_) => panic!("a seam beside a held log is refused"),
    }

    drop(first);
    server.stop().await;
}
