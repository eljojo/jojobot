//! **A start that gives up waiting for the log's single-writer lock says another writer holds the
//! log.** One server instance is the only writer of the log. A second one over the same store waits
//! for the lock the first one keeps, and gives up. "The memory store could not be reached", the
//! sentence for a store that cannot be talked to at all, sends a reader looking at the wrong thing.

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, NewEntity};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_writer_says_another_writer_holds_the_log() {
    let scratch = Scratch::new("lock-wait-names-the-writer");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "lockwait")
        .await
        .expect("a database of its own");
    jojobot_adapters::testing::begin_fresh_log(&pool).await;
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log(&pool).await;
    let first = Writer::over(&pool).await.expect("the first writer opens");

    let refused = Writer::over(&pool).await.err();
    let said = refused.expect("a second writer is refused").to_string();
    assert!(said.contains("another writer holds the log"), "{said}");
    assert!(!said.contains("could not be reached"), "{said}");

    // The pair: the lock is the cause. Once the first writer is gone, a second one writes.
    drop(first);
    let second = Writer::over(&pool).await.expect("the lock is free");
    second
        .writes(Clock::Real)
        .add_entity(NewEntity::new(
            EntityId("person:marge".into()),
            "Marge",
            "fixture",
        ))
        .await
        .expect("the write lands once no other writer holds the log")
        .written()
        .expect("not blocked");
    server.stop().await;
}
