//! **The store's history marks where a session starts and ends** (rule 197), whatever else
//! the writer's queue holds when it does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Timestamp;
use jojobot_domain::log::RunId;
use jojobot_domain::log::sessions::Sessions;
use jojobot_domain::memory::{Entity, EntityId, NewEntity};
use jojobot_domain::session::{SessionError, SessionState};
use tokio::sync::oneshot;

use crate::dolt_log::tests::{lost_commit_reply_proxy_when, unsent_commit_proxy_when};
use crate::import_activation::ImportOutcome;
use crate::session_import::import_sessions_once;
use crate::session_import::legacy_rows::{LegacyRows, LegacyRun};
use crate::testing::{TestStore, start_run};
use crate::writer::Writer;

/// A store of its own that holds one bot.
async fn world(label: &str) -> (sqlx::MySqlPool, TestStore) {
    let pool = crate::testing::shared_database(label)
        .await
        .expect("a database of its own");
    crate::testing::booted(&pool).await;
    let store = opened(&pool).await;
    (pool, store)
}

/// The store over `pool`, holding one bot and a completed sessions import.
async fn opened(pool: &sqlx::MySqlPool) -> TestStore {
    let store = TestStore::open(pool).await;
    add(&store, "bot:marge").await;
    import_sessions_once(&store.writer(), pool, &[], &[], Timestamp::UNIX_EPOCH)
        .await
        .expect("the sessions import completes");
    store
}

async fn add(store: &TestStore, handle: &str) -> Entity {
    store
        .writes
        .add_entity(NewEntity::new(EntityId(handle.into()), handle, "fixture"))
        .await
        .expect("the entity is created")
        .written()
        .expect("not blocked")
}

/// Wrap `run` through a store whose connection drops at the wrap's COMMIT, and hand back
/// what the wrap was told and the store's marks. `lands` says whether the store was sent
/// that COMMIT.
async fn wrap_without_an_answer(
    label: &str,
    run: &'static str,
    lands: bool,
) -> (Result<(), SessionError>, Vec<String>) {
    let pool = crate::testing::shared_database(label)
        .await
        .expect("a database of its own");
    let armed = Arc::new(AtomicBool::new(false));
    let upstream = pool.connect_options().get_port();
    let (port, dropped, proxy) = if lands {
        lost_commit_reply_proxy_when(upstream, armed.clone()).await
    } else {
        unsent_commit_proxy_when(upstream, armed.clone()).await
    };
    let through = sqlx::mysql::MySqlPoolOptions::new()
        .connect_lazy_with((*pool.connect_options()).clone().port(port));
    let store = opened(&through).await;
    let writer = store.writer();
    start_run(&writer, run, "bot:marge").await;
    // A change that no mark holds yet, so that a mark of the wrap has something to record
    // even when the wrap itself changed nothing.
    add(&store, "person:maude").await;
    writer.drain().await;

    armed.store(true, Ordering::SeqCst);
    let told = close(writer.clone(), run).await;
    writer.drain().await;
    dropped.notified().await;

    let marks = marks(&pool).await;
    proxy.abort();
    (told, marks)
}

fn sessions(writer: &Writer) -> Sessions {
    Sessions::over_log(writer.family_port()).serialised_by(writer.serial())
}

/// Wrap `run`, as the job a served verb is.
async fn wrap(writer: Writer, run: &'static str) {
    close(writer, run).await.expect("the run wraps");
}

/// What a wrap of `run` is told.
async fn close(writer: Writer, run: &'static str) -> Result<(), SessionError> {
    let sessions = sessions(&writer);
    writer
        .run_as_a_job(async move {
            sessions
                .close(&RunId(run.into()), SessionState::Wrapped, Timestamp::now())
                .await
        })
        .await
}

/// Hold the writer at a job that ends when the case says so, so that what the case sends
/// next waits in the queue together.
async fn hold(writer: &Writer) -> oneshot::Sender<()> {
    let (release, held) = oneshot::channel::<()>();
    let before = writer.submitted_jobs();
    let holder = writer.clone();
    tokio::spawn(async move {
        holder
            .run_as_a_job(async move {
                let _ = held.await;
            })
            .await;
    });
    queued(writer, before + 1).await;
    release
}

async fn queued(writer: &Writer, jobs: u64) {
    while writer.submitted_jobs() < jobs {
        tokio::task::yield_now().await;
    }
}

async fn marks(pool: &sqlx::MySqlPool) -> Vec<String> {
    sqlx::query_scalar("SELECT message FROM dolt_log")
        .fetch_all(pool)
        .await
        .expect("the store keeps its own history")
}

fn marked(marks: &[String], boundary: &str) -> bool {
    marks.iter().any(|mark| mark.contains(boundary))
}

#[tokio::test]
async fn two_ends_that_wait_in_the_queue_together_are_both_marked() {
    let (pool, store) = world("session-marks-together").await;
    let writer = store.writer();
    start_run(&writer, "run-alpha", "bot:marge").await;
    start_run(&writer, "run-beta", "bot:marge").await;

    let release = hold(&writer).await;
    let before = writer.submitted_jobs();
    let first = tokio::spawn(wrap(writer.clone(), "run-alpha"));
    let second = tokio::spawn(wrap(writer.clone(), "run-beta"));
    queued(&writer, before + 2).await;
    release.send(()).expect("the holding job waits");
    first.await.expect("the first wrap ends");
    second.await.expect("the second wrap ends");
    writer.drain().await;

    let marks = marks(&pool).await;
    for boundary in [
        "session run-alpha (bot:marge) ended wrapped",
        "session run-beta (bot:marge) ended wrapped",
    ] {
        assert!(marked(&marks, boundary), "{boundary}: {marks:?}");
    }
}

/// **One batch is one change to the store, so one mark names every end in it.** Two runs that
/// end in the same batch are joined in the single mark of that batch.
#[tokio::test]
async fn one_batch_that_ends_two_runs_names_both_in_one_mark() {
    use jojobot_domain::log::sessions::{Change, SessionEvent};
    let (pool, store) = world("session-marks-one-batch").await;
    let writer = store.writer();
    start_run(&writer, "run-delta", "bot:marge").await;
    start_run(&writer, "run-epsilon", "bot:marge").await;

    let ends = ["run-delta", "run-epsilon"].map(|run| SessionEvent::SessionChanged {
        run: RunId(run.into()),
        change: Change::State {
            state: SessionState::Abandoned,
            by: None,
            displaced_by: None,
        },
        at: Timestamp::now(),
    });
    let sessions = sessions(&writer);
    writer
        .run_as_a_job(async move {
            sessions
                .log()
                .execute(
                    None,
                    Timestamp::now(),
                    jojobot_domain::log::projection::Member::Sessions,
                    move |_| {
                        Ok::<_, SessionError>(jojobot_domain::log::command::Prepared {
                            events: ends.to_vec(),
                            answer: ((), String::new()),
                        })
                    },
                )
                .await
                .expect("both ends land in one batch");
        })
        .await;
    writer.drain().await;

    let marks = marks(&pool).await;
    let one = marks
        .iter()
        .find(|mark| mark.contains("session run-delta (bot:marge) ended abandoned"))
        .unwrap_or_else(|| panic!("no mark of the batch: {marks:?}"));
    assert!(
        one.contains("; ") && one.contains("session run-epsilon (bot:marge) ended abandoned"),
        "{one}"
    );
}

#[tokio::test]
async fn an_end_accepted_before_the_writer_finishes_is_marked() {
    let (pool, store) = world("session-marks-finish").await;
    let writer = store.writer();
    start_run(&writer, "run-gamma", "bot:marge").await;

    let release = hold(&writer).await;
    let before = writer.submitted_jobs();
    let wrapped = tokio::spawn(wrap(writer.clone(), "run-gamma"));
    queued(&writer, before + 1).await;
    let closing = writer.clone();
    let finished = tokio::spawn(async move { closing.finish(async {}).await });
    queued(&writer, before + 2).await;
    release.send(()).expect("the holding job waits");
    wrapped.await.expect("the wrap ends");
    finished.await.expect("the writer finishes");

    let marks = marks(&pool).await;
    assert!(
        marked(&marks, "session run-gamma (bot:marge) ended wrapped"),
        "{marks:?}"
    );
}

#[tokio::test]
async fn a_mark_that_fails_warns_and_the_write_stands() {
    let log = crate::log_capture::log_sink();
    let (pool, store) = world("session-marks-failed").await;
    let writer = store.writer();
    let nowhere = crate::testing::shared_database("session-marks-nowhere")
        .await
        .expect("a database of its own");
    nowhere.close().await;
    let seam = writer.seam().expect("the ledgers are open");
    assert!(seam.marks_to.set(nowhere.into()).is_ok(), "set once");

    start_run(&writer, "run-zeta", "bot:marge").await;
    wrap(writer.clone(), "run-zeta").await;
    writer.drain().await;

    let marks = marks(&pool).await;
    assert!(!marked(&marks, "run-zeta"), "the marks did fail: {marks:?}");
    let said = log.text();
    assert!(
        said.lines()
            .any(|line| line.contains("WARN") && line.contains("run-zeta")),
        "{said}"
    );
}

#[tokio::test]
async fn a_lost_acknowledgement_still_marks_the_end_of_the_run() {
    let (told, marks) = wrap_without_an_answer("session-marks-lost-ack", "run-eta", true).await;

    told.expect("the caller is told the wrap landed");
    assert!(
        marked(&marks, "session run-eta (bot:marge) ended wrapped"),
        "{marks:?}"
    );
}

#[tokio::test]
async fn a_commit_that_did_not_land_marks_no_end() {
    let (told, marks) = wrap_without_an_answer("session-marks-unsent", "run-theta", false).await;

    assert!(
        told.is_err(),
        "the caller is told nothing landed, or does not know"
    );
    assert!(
        marked(&marks, "session run-theta (bot:marge) opened"),
        "the control: {marks:?}"
    );
    assert!(
        !marked(&marks, "session run-theta (bot:marge) ended"),
        "{marks:?}"
    );
}

#[tokio::test]
async fn an_import_of_ended_sessions_marks_nothing() {
    let pool = crate::testing::legacy_import_database("session-marks-import")
        .await
        .expect("a database with the legacy tables");
    let legacy = LegacyRows::new(&pool, Timestamp::UNIX_EPOCH);
    legacy
        .run(
            "card-iota",
            LegacyRun {
                sid: "iota",
                bot: "bot:marge",
                focus: "a case",
                started_at: Timestamp::UNIX_EPOCH,
                timezone: None,
                started_on: None,
                key_hash: None,
            },
        )
        .await;
    legacy.close("card-iota", SessionState::Wrapped).await;
    let store = TestStore::open(&pool).await;
    let known = [add(&store, "bot:marge").await];

    let imported = import_sessions_once(&store.writer(), &pool, &known, &[], Timestamp::UNIX_EPOCH)
        .await
        .expect("the sessions import completes");
    store.writer().drain().await;

    assert!(
        matches!(imported, ImportOutcome::Done { events } if events > 0),
        "the import brought the run in"
    );
    let marks = marks(&pool).await;
    assert!(!marked(&marks, "iota"), "{marks:?}");
}
