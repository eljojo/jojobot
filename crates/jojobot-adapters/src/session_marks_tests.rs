//! **The store's history marks where a session starts and ends** (rule 197), whatever else
//! the writer's queue holds when it does.

use jiff::{SignedDuration, Timestamp};
use jojobot_domain::log::RunId;
use jojobot_domain::log::command::{Log, Prepared};
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions::{prepare_close, sweep_and_find};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::session::{SessionError, SessionState};
use tokio::sync::oneshot;

use crate::session_import::import_sessions_once;
use crate::testing::{TestStore, start_run};
use crate::writer::Writer;

/// A store of its own that holds one bot.
async fn world(label: &str) -> (sqlx::MySqlPool, TestStore) {
    let pool = crate::testing::shared_database(label)
        .await
        .expect("a database of its own");
    crate::testing::booted(&pool).await;
    let store = TestStore::open(&pool).await;
    store
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:marge".into()),
            "bot:marge",
            "fixture",
        ))
        .await
        .expect("the entity is created")
        .written()
        .expect("not blocked");
    import_sessions_once(&store.writer(), &pool, &[], &[], Timestamp::UNIX_EPOCH)
        .await
        .expect("the sessions import completes");
    (pool, store)
}

fn sessions(writer: &Writer) -> Log {
    Log::new(writer.family_port(), "sessions").serialised_by(writer.serial())
}

/// Wrap `run`, as the job a served verb is.
async fn wrap(writer: Writer, run: &'static str) {
    let sessions = sessions(&writer);
    writer
        .run_as_a_job(async move {
            let id = RunId(run.into());
            sessions
                .execute(None, Timestamp::now(), Member::Sessions, move |view| {
                    let at = Timestamp::now();
                    let decided =
                        prepare_close(view.sessions, &id, SessionState::Wrapped, None, at)?;
                    Ok::<_, SessionError>(Prepared {
                        events: decided.events,
                        answer: ((), String::new()),
                    })
                })
                .await
                .expect("the run wraps");
        })
        .await;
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
async fn one_sweep_of_two_runs_names_both_in_one_mark() {
    let (pool, store) = world("session-marks-sweep").await;
    let writer = store.writer();
    start_run(&writer, "run-delta", "bot:marge").await;
    start_run(&writer, "run-epsilon", "bot:marge").await;

    let later = Timestamp::now() + SignedDuration::from_hours(48);
    sessions(&writer)
        .execute(None, later, Member::Sessions, move |view| {
            let bot = view
                .claims
                .resolve("bot:marge")
                .cloned()
                .expect("the bot resolves");
            let swept = sweep_and_find(view.sessions, &bot, later, None)?;
            Ok::<_, SessionError>(Prepared {
                events: swept.events,
                answer: ((), String::new()),
            })
        })
        .await
        .expect("the sweep lands");
    writer.drain().await;

    let marks = marks(&pool).await;
    let one = marks
        .iter()
        .find(|mark| mark.contains("session run-delta (bot:marge) ended abandoned"))
        .unwrap_or_else(|| panic!("no mark of the sweep: {marks:?}"));
    assert!(
        one.contains("; ") && one.contains("session run-epsilon (bot:marge) ended abandoned"),
        "{one}"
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
