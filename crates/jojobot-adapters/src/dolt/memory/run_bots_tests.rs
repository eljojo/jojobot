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
