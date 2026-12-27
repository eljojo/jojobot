//! **What stops a piece of work is read from the store, over both stores.**
//!
//! The readiness question reads other things' folded fields and whether they
//! are archived. A fake that stores a list verbatim cannot show how a real store
//! returns one, so the same case runs over the log and over a real store: work
//! whose dependencies are finished is ready, work with an unfinished one is not
//! and names it, and archiving a finished dependency blocks the work that
//! needed it.

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::log_harness::LogHarness;
use jojobot_adapters::testing::{free_port, migrated_database, start_unhurried};
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::readiness::{Blocker, Why};
use jojobot_domain::memory::{EntityId, Guarded, NewEntity};
use jojobot_domain::testing::*;

/// A piece of work holding these fields, all of them setting the thing.
async fn work(memory: &Writes, handle: &str, held: &[(&str, &str)]) {
    let id = EntityId(handle.to_string());
    let added = memory
        .add_entity(NewEntity::new(id.clone(), handle.to_string(), "user-named"))
        .await;
    assert!(matches!(added, Ok(Guarded::Written(_))), "{added:?}");
    let mut note = build_new_fact(id, "what it holds", date(2026, 10, 1));
    for (key, value) in held {
        note.fields.insert(key.to_string(), value.to_string());
        note.sets.insert(key.to_string());
    }
    let captured = memory.capture(note).await;
    assert!(matches!(captured, Ok(Guarded::Written(_))), "{captured:?}");
}

/// What stops one piece of work, read the way a recall reads it.
fn blockers(memory: &Reads, handle: &str) -> Vec<Blocker> {
    let moment = memory
        .moment(jiff::Timestamp::now(), None)
        .expect("one moment");
    let work = moment
        .thing(&EntityId(handle.to_string()))
        .expect("it exists");
    let fields = work.fields().expect("the fields read");
    work.blockers(&fields).expect("what stops it")
}

fn unfinished(handle: &str) -> Blocker {
    Blocker::Dependency {
        handle: handle.to_string(),
        why: Why::Unfinished,
    }
}

/// The case, over any store.
async fn readiness_is_read_from_the_store(memory: &Writes, reads: &Reads) {
    work(memory, "work:sigma", &[("status", "done")]).await;
    work(memory, "work:tau", &[("status", "done")]).await;
    work(memory, "work:loop-check-in", &[("status", "now")]).await;
    work(
        memory,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma, work:tau")],
    )
    .await;
    work(
        memory,
        "work:first-mix",
        &[
            ("status", "next"),
            ("depends_on", "work:sigma, work:loop-check-in"),
        ],
    )
    .await;

    assert_eq!(blockers(reads, "work:phi"), []);
    assert_eq!(
        blockers(reads, "work:first-mix"),
        [unfinished("work:loop-check-in")]
    );

    memory
        .archive_entity(
            &EntityId("work:sigma".to_string()),
            "no longer tracked",
            None,
        )
        .await
        .expect("it archives");
    assert_eq!(
        blockers(reads, "work:phi"),
        [Blocker::Dependency {
            handle: "work:sigma".to_string(),
            why: Why::Archived,
        }]
    );
}

#[tokio::test]
async fn over_the_log_readiness_is_read_from_the_store() {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let harness = LogHarness::boot(&Default::default(), &shipped).await;
    readiness_is_read_from_the_store(&harness.writes, &harness.reads).await;
}

/// A real store of this case's own, migrated and seeded with the kinds.
async fn a_real_store(label: &str) -> (Dolt, sqlx::MySqlPool, std::path::PathBuf) {
    let dir = jojobot_adapters::testing::scratch_path(&format!("jojobot-ready-{label}"));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let store = start_unhurried(&dir, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, label)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    (store, pool, dir)
}

#[tokio::test]
async fn over_the_real_store_readiness_is_read_from_the_store() {
    let (mut store, pool, dir) = a_real_store("ready").await;
    // The case archives, which is decided over the claims State a writer holds.
    let writer = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let rail = writer.writer();
    let writes = Writes::over_log(rail.family_port(), jojobot_domain::clock::Clock::Real)
        .serialised_by(rail.serial());
    readiness_is_read_from_the_store(&writes, &writer.reads()).await;
    store.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
