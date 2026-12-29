//! **A verb of `Writes` on the log path, run in the writer's queue over the real store.**
//! The seam the writer holds commits through the store's own log from inside the writer's
//! job; nothing else has run a verb that way.

use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::Position;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::{EntityId, NewEntity};

use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

/// A store with one thing, added by the writer so its State holds it and its ledgers are
/// open, and the handle over the writer's log that runs its verbs in the writer's queue.
async fn world(name: &str) -> (Scratch, Dolt, Writer, sqlx::MySqlPool, Writes, EntityId) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&pool).await;
    crate::testing::declare_shipped_kinds_in_the_log(&pool).await;

    let homer = EntityId("person:homer".into());
    let writer = crate::testing::writer_over(&pool).await;
    let adding = writer.writes(Clock::Real);
    let added = homer.clone();
    async move {
        adding
            .add_entity(NewEntity::new(added, "Homer", "fixture"))
            .await
            .expect("add")
            .written()
            .expect("written");
    }
    .await;
    let writes = writer.writes(Clock::Real);
    (scratch, server, writer, pool, writes, homer)
}

fn reads_of(writer: &Writer) -> Reads {
    Reads::new(Arc::new(writer.clone()))
}

/// **A verb called outside any job enters the writer's queue, commits through the store's
/// log from inside the job, and the State reads it back.** The page is one batch of the
/// log beside the import and the thing.
#[tokio::test]
async fn a_verb_called_outside_a_job_commits_over_the_real_store_and_reads_back() {
    let (_scratch, mut server, writer, _pool, writes, homer) = world("serial-outside").await;

    let stored = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        writes.set_prose(&homer, "Homer keeps bees.", None),
    )
    .await
    .expect("the verb does not hang in the writer's queue")
    .expect("the page commits");

    assert_eq!(stored, "Homer keeps bees.");
    assert!(
        reads_of(&writer)
            .has_prose(&homer)
            .expect("the State reads"),
        "the State serves the page the verb committed"
    );
    let batches = writer
        .log()
        .read_from(Position(0), 10)
        .await
        .expect("the log reads");
    assert_eq!(batches.len(), 3, "the import, the thing and the page");
    writer.drain().await;
    server.stop().await;
}
