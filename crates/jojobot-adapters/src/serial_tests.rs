//! **A verb of `Writes` on the log path, run in the writer's queue over the real store.**
//! The seam the writer holds commits through the store's own log from inside the writer's
//! job; nothing else has run a verb that way.

use jojobot_domain::log::LogStore;
use std::sync::Arc;

use jojobot_domain::clock::Clock;
use jojobot_domain::log::Position;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::log::projection::FamilyLender;
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity};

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
    let writer = Writer::default();
    let homer = EntityId("person:homer".into());
    crate::testing::open_seam(&writer, &pool).await;
    let adding = Writes::over_log(writer.family_port(), Clock::Real).serialised_by(writer.serial());
    let added = homer.clone();
    writer
        .run(async move {
            adding
                .add_entity(NewEntity::new(added, "Homer", "fixture"))
                .await
                .expect("add")
                .written()
                .expect("written");
        })
        .await;
    let writes = Writes::over_log(writer.family_port(), Clock::Real).serialised_by(writer.serial());
    (scratch, server, writer, pool, writes, homer)
}

fn reads_of(writer: &Writer) -> Reads {
    let seam = writer.seam().expect("the ledgers are open");
    Reads::new(
        seam as Arc<dyn FamilyLender>,
        Arc::new(|| Ok::<(), MemoryError>(())),
    )
}

/// **A verb called outside any job enters the writer's queue, commits through the store's
/// log from inside the job, and the State reads it back.** The page is one batch of the
/// log beside the import and the thing.
#[tokio::test]
async fn a_verb_called_outside_a_job_commits_over_the_real_store_and_reads_back() {
    let (_scratch, mut server, writer, pool, writes, homer) = world("serial-outside").await;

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
            .await
            .expect("the State reads"),
        "the State serves the page the verb committed"
    );
    let batches = writer
        .shared_log(&pool)
        .read_from(Position(0), 10)
        .await
        .expect("the log reads");
    assert_eq!(
        batches.len(),
        5,
        "the import, the two batches that declare the shipped kinds, the thing and the page"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A verb called from inside a job runs in place**, as a nested rail does: the queue
/// does not wait for itself.
#[tokio::test]
async fn a_verb_called_inside_a_job_runs_in_place_over_the_real_store() {
    let (_scratch, mut server, writer, pool, writes, homer) = world("serial-inside").await;

    let called = writes.clone();
    let named = homer.clone();
    let stored = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        writer.run(async move { called.set_prose(&named, "Homer keeps bees.", None).await }),
    )
    .await
    .expect("the verb does not wait for the queue it already runs in")
    .expect("the page commits");

    assert_eq!(stored, "Homer keeps bees.");
    assert!(
        reads_of(&writer)
            .has_prose(&homer)
            .await
            .expect("the State reads")
    );
    let batches = writer
        .shared_log(&pool)
        .read_from(Position(0), 10)
        .await
        .expect("the log reads");
    assert_eq!(
        batches.len(),
        5,
        "the import, the two batches that declare the shipped kinds, the thing and the page"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A handle over the writer's log built with no runner refuses its first verb**, and the
/// store is not asked: over the real store the same verb would be refused from inside it.
#[tokio::test]
async fn a_handle_over_the_writers_log_with_no_runner_refuses_before_the_store() {
    let (_scratch, mut server, writer, pool, _writes, homer) = world("serial-bare").await;
    let bare = Writes::over_log(writer.family_port(), Clock::Real);

    let refused = bare.set_prose(&homer, "Homer keeps bees.", None).await;

    assert!(matches!(refused, Err(MemoryError::Store(_))), "{refused:?}");
    assert!(
        !reads_of(&writer)
            .has_prose(&homer)
            .await
            .expect("the State reads"),
        "nothing was written"
    );
    let batches = writer
        .shared_log(&pool)
        .read_from(Position(0), 10)
        .await
        .expect("the log reads");
    assert_eq!(
        batches.len(),
        4,
        "the import, the two batches that declare the shipped kinds and the thing: nothing more"
    );
    writer.drain().await;
    server.stop().await;
}
