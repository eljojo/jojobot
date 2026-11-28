//! **The run lookup a handle over the log holds**, against the session rows it reads.

use jojobot_domain::log::RunId;
use jojobot_domain::memory::EntityId;

use super::DoltMemory;

async fn open(name: &str) -> (DoltMemory, sqlx::MySqlPool) {
    let pool = crate::testing::shared_database(name)
        .await
        .expect("a database");
    crate::dolt::migrate::run(&pool).await.expect("the schema");
    (DoltMemory::open(pool.clone()), pool)
}

async fn run(pool: &sqlx::MySqlPool, id: &str, sid: &str, bot: &str, state: &str, started: &str) {
    sqlx::query(
        "INSERT INTO session (id, sid, bot, focus, started_at, state) VALUES (?, ?, ?, '', ?, ?)",
    )
    .bind(id)
    .bind(sid)
    .bind(bot)
    .bind(started)
    .bind(state)
    .execute(pool)
    .await
    .expect("the run is stored");
}

/// **A run answers the bot its session row names, a run no row answers to is absent, and
/// a sid that two runs share answers the active one**, whatever order the rows were
/// written in.
#[tokio::test]
async fn the_run_lookup_answers_the_bot_of_the_active_run_and_nobody_for_an_unknown_run() {
    let (memory, pool) = open("runbotslookup").await;
    // A wrapped run that started later is not the active one: the active run wins.
    run(
        &pool,
        "s1",
        "abcd",
        "bot:marge",
        "active",
        "2026-11-25T01:00:00Z",
    )
    .await;
    run(
        &pool,
        "s2",
        "abcd",
        "bot:homer",
        "wrapped",
        "2026-11-25T02:00:00Z",
    )
    .await;
    run(
        &pool,
        "s3",
        "efgh",
        "bot:lisa",
        "active",
        "2026-11-25T03:00:00Z",
    )
    .await;

    let lookup = memory.run_bots();
    let bots = lookup(vec![
        RunId("abcd".into()),
        RunId("efgh".into()),
        RunId("none".into()),
    ])
    .await
    .expect("the lookup answers");

    assert_eq!(
        bots.get(&RunId("abcd".into())),
        Some(&EntityId("bot:marge".into())),
        "a shared sid answers the active run"
    );
    assert_eq!(
        bots.get(&RunId("efgh".into())),
        Some(&EntityId("bot:lisa".into()))
    );
    assert!(!bots.contains_key(&RunId("none".into())), "no row, no bot");
    assert!(
        lookup(Vec::new()).await.expect("answers").is_empty(),
        "no run asked, nothing read"
    );
}

/// **A sid that two runs share, with no active run, answers the one that started
/// last**, whatever order the rows were written in, and the lowest id when both
/// started together.
#[tokio::test]
async fn a_shared_sid_with_no_active_run_answers_the_latest_to_start() {
    let (memory, pool) = open("runbotslatest").await;
    // The later start is written first, so the answer is not the first or the last row.
    run(
        &pool,
        "s2",
        "ijkl",
        "bot:marge",
        "wrapped",
        "2026-11-25T02:00:00Z",
    )
    .await;
    run(
        &pool,
        "s1",
        "ijkl",
        "bot:homer",
        "wrapped",
        "2026-11-25T01:00:00Z",
    )
    .await;
    // Two runs that started together: the lowest id answers.
    run(
        &pool,
        "t2",
        "mnop",
        "bot:lisa",
        "wrapped",
        "2026-11-25T03:00:00Z",
    )
    .await;
    run(
        &pool,
        "t1",
        "mnop",
        "bot:bart",
        "wrapped",
        "2026-11-25T03:00:00Z",
    )
    .await;

    let bots = memory.run_bots()(vec![RunId("ijkl".into()), RunId("mnop".into())])
        .await
        .expect("the lookup answers");
    assert_eq!(
        bots.get(&RunId("ijkl".into())),
        Some(&EntityId("bot:marge".into())),
        "the latest to start answers"
    );
    assert_eq!(
        bots.get(&RunId("mnop".into())),
        Some(&EntityId("bot:bart".into())),
        "the lowest id answers a tie"
    );
}
