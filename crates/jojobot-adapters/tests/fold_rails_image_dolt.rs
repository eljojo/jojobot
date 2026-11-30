//! **The in-memory image of sessions held to the real
//! store** (decision log 292, 435).
//!
//! The same walks the fakes run in `fold_rails_image_tests`, over a real Dolt
//! store: every kind of write goes through the image and, after each one, every
//! read is asked of the image and of the store, and the reads the image serves
//! must have made no call to the store.

use std::sync::Arc;

use jojobot_adapters::counted_rails::CountedSessions;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::fold::sessions::FoldedSessions;
use jojobot_adapters::fold_rails_battery::{SessionRails, walk_every_kind_of_session_write};
use jojobot_adapters::testing::{Scratch, free_port, migrated_database, shared_database};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::EntityId;
use jojobot_domain::session::history::WriteStamp;

/// The session reads the image serves. Each is added in the commit that
/// switches it.
const SWITCHED_SESSIONS: &[&str] = &[
    "read_session",
    "sessions_of",
    "summaries_of",
    "all_summaries",
    "summary_of",
    "run_counts",
    "call_counts",
    "served_days",
    "all_sessions",
    "charter_change_of",
    "session_history",
    "journal_history",
    "scan_session_history",
    "live_by_agent",
];

async fn database(what: &str) -> sqlx::MySqlPool {
    prepared(shared_database(what).await.expect("a database of its own")).await
}

/// A database on a server of the case's own, for a case that stops the server.
async fn database_on(server: &Dolt, what: &str) -> sqlx::MySqlPool {
    prepared(
        migrated_database(server, what)
            .await
            .expect("a database of its own"),
    )
    .await
}

async fn prepared(pool: sqlx::MySqlPool) -> sqlx::MySqlPool {
    migrate::run(&pool).await.expect("the schema");
    pool
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_session_image_answers_as_the_real_store_does_after_every_kind_of_write() {
    let pool = database("sessions").await;
    let stamp = WriteStamp::new();
    let writer = jojobot_adapters::writer::Writer::default();
    let store = Arc::new(
        DoltSessions::open(pool)
            .stamped_by(stamp.clone())
            .with_writer(writer.clone()),
    );
    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), stamp, Clock::Real).with_writer(writer);
    folded.rebuild().await.expect("the image loads");
    let rails = SessionRails {
        folded: &folded,
        direct: &*store,
        counted: &counted,
        switched: SWITCHED_SESSIONS,
    };
    walk_every_kind_of_session_write(&rails).await;
}

/// **A boot reads the history a store already holds, and the histories then
/// answer with the store gone.** The changes and the wordings were written
/// before the image existed, as the deployed build's store holds them. The store
/// is stopped after the boot, so a history that reached it would fail, and the
/// counted wrapper says no read was made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_over_history_already_stored_answers_every_run_with_the_store_gone() {
    use jojobot_domain::session::history::ChangeKind;
    use jojobot_domain::session::{NewEntry, NewSession, Sessions, Sid};
    let scratch = Scratch::new("run-history-boot");
    let mut server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = database_on(&server, "run_history_boot").await;
    let stamp = WriteStamp::new();
    let writer = jojobot_adapters::writer::Writer::default();
    let store = Arc::new(
        DoltSessions::open(pool)
            .stamped_by(stamp.clone())
            .with_writer(writer.clone()),
    );
    let at = |second: i64| {
        jiff::Timestamp::from_second(1_790_000_000 + second).expect("a valid instant")
    };
    let run = store
        .begin(NewSession {
            bot: EntityId("bot:gamma".into()),
            sid: Sid("hb01".into()),
            focus: "reading".into(),
            started_at: at(0),
            timezone: None,
            started_on: None,
            id: None,
            key_hash: Some("a-hash-that-must-not-be-read-back".into()),
        })
        .await
        .expect("begin");
    let entry = store
        .append(&run.id, NewEntry::manual("first wording", at(1), None))
        .await
        .expect("append");
    store
        .amend_last(&run.id, "second wording")
        .await
        .expect("amend");
    store.set_focus(&run.id, "writing").await.expect("focus");
    store
        .set_key_hash(&run.id, "another-hash", &Default::default())
        .await
        .expect("rekey");

    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), stamp, Clock::Real).with_writer(writer);
    folded.rebuild().await.expect("the image loads");
    let changes_from_store = store
        .session_history(&run.id)
        .await
        .expect("the store answers");
    let wordings_from_store = store
        .journal_history(&run.id, &entry.id)
        .await
        .expect("the store answers");
    server.stop().await;
    counted.calls.reset();

    assert_eq!(
        folded
            .session_history(&run.id)
            .await
            .expect("the image answers"),
        changes_from_store
    );
    assert_eq!(
        folded
            .journal_history(&run.id, &entry.id)
            .await
            .expect("the image answers"),
        wordings_from_store
    );
    assert_eq!(
        counted.calls.reads(),
        0,
        "a history reached the store: {:?}",
        counted.calls.seen()
    );
    // Pinned from what the store wrote, not from the comparison above.
    assert_eq!(
        changes_from_store
            .iter()
            .map(|c| c.changed)
            .collect::<Vec<_>>(),
        [
            ChangeKind::Begin,
            ChangeKind::Entry,
            ChangeKind::AmendLast,
            ChangeKind::Focus,
            ChangeKind::Key
        ]
        .map(Some)
    );
    assert_eq!(
        changes_from_store
            .iter()
            .map(|c| c.ordinal)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(
        wordings_from_store
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>(),
        vec!["first wording", "second wording"]
    );
    assert!(
        !format!("{changes_from_store:?}").contains("hash"),
        "a hash is in the account: {changes_from_store:?}"
    );
}

/// **A run the store cannot read leaves no image, and the reads stay correct**
/// because they go to the store, which refuses the way it always did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_the_store_cannot_read_leaves_no_image_and_the_reads_go_to_the_store() {
    use jojobot_domain::session::Sessions;
    let pool = database("damaged_run").await;
    sqlx::query(
        "INSERT INTO session (id, sid, bot, focus, started_at, state)
         VALUES ('damaged', NULL, 'bot:gamma', 'what it was doing', '2026-01-01T00:00:00Z', 'garbage')",
    )
    .execute(&pool)
    .await
    .expect("the board takes the row");
    let stamp = WriteStamp::new();
    let writer = jojobot_adapters::writer::Writer::default();
    let store = Arc::new(
        DoltSessions::open(pool)
            .stamped_by(stamp.clone())
            .with_writer(writer.clone()),
    );
    let counted = Arc::new(CountedSessions::new(store.clone()));
    let folded = FoldedSessions::new(counted.clone(), stamp, Clock::Real).with_writer(writer);
    assert!(
        folded.rebuild().await.is_err(),
        "a board with a run nobody can read does not fill an image"
    );
    counted.calls.reset();
    assert_eq!(
        format!("{:?}", folded.all_sessions().await),
        format!("{:?}", store.all_sessions().await),
        "the reads answer as the store does"
    );
    assert_eq!(
        counted.calls.reads(),
        1,
        "with no image the read reaches the store: {:?}",
        counted.calls.seen()
    );
}
