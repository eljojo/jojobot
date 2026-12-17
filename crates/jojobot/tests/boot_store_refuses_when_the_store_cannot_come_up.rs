//! **The failures `boot_store` does not swallow.**
//!
//! Mail and sessions are served from the store, so a server that came up
//! without one would have no board to read and no run to resume, and would
//! report that emptiness as the truth. A read of a projection
//! is best-effort (see `boot_store_survives_a_downstream_read_failure.rs`);
//! the decisions here go the other way.
//!
//! - **The store does not come up.** Occupying the port ahead of time is enough
//!   to make it fail, with nothing about the data directory or the schema in play.
//! - **The role renewals cannot be read.** A State without them serves every role at
//!   the moment of its claim, so a live lease reads as lapsed and a rival can take it.

use jojobot_domain::clock::Clock;

use jojobot_adapters::testing::Scratch;

#[tokio::test]
async fn boot_store_refuses_when_the_port_is_already_taken() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-refuses");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());

    // Hold a configured port so the harness cannot replace it after a bind refusal.
    let blocker = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a configured port");
    let port = blocker.local_addr().expect("the held port").port();

    let failed = jojobot::wiring::boot_store(&path, port, Clock::Real).await;
    assert!(
        failed.is_err(),
        "the store failing to come up must refuse the boot rather than continue past it"
    );

    drop(blocker);
    drop(scratch);
}

/// Every row of the event log and of the snapshots, as one count of each.
async fn written(pool: &sqlx::MySqlPool) -> (i64, i64) {
    let count = async |table: &str| -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(pool)
            .await
            .expect("the table counts")
    };
    (count("event_log").await, count("log_snapshot").await)
}

/// **A boot that cannot read the role renewals stops, says which table and why, and has
/// written nothing.** The log is begun and holds no declared kind, so the boot has kinds to
/// append right after the load: a load placed after that write leaves more events. The
/// same store boots once the table is back, and appends them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn boot_store_refuses_when_the_role_renewals_cannot_be_read() {
    use jojobot_adapters::dolt::{Dolt, migrate};

    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-without-renewals");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let _scratch = Scratch(path.clone());
    let port = jojobot_adapters::testing::free_port();
    let mut server = Dolt::start(&path, port).await.expect("the seeding store");
    migrate::run(server.pool()).await.expect("the schema");
    jojobot_adapters::testing::begin_fresh_log(server.pool()).await;
    // An earlier start opened this log, so it holds the snapshot an open makes when it finds
    // none. Every later open reads that one and stores nothing.
    let earlier = jojobot_adapters::writer::Writer::default();
    earlier
        .open_ledgers(server.pool())
        .await
        .expect("the log opens");
    earlier.drain().await;
    drop(earlier);
    sqlx::query("RENAME TABLE role_lease_heartbeat TO role_lease_heartbeat_away")
        .execute(server.pool())
        .await
        .expect("the table is taken away");
    let before = written(server.pool()).await;
    assert_eq!(before.1, 1, "the earlier open left its snapshot");
    server.stop().await;

    let refused = jojobot::wiring::boot_store(&path, port, Clock::Real).await;
    let Err(error) = refused else {
        panic!("a boot that cannot read the role renewals must stop");
    };
    let said = format!("{error:#}");
    assert!(
        said.contains("the table `role_lease_heartbeat` could not be read"),
        "the stop names the table: {said}"
    );
    assert!(
        said.contains("table not found: role_lease_heartbeat"),
        "the stop carries the error of the store: {said}"
    );

    let mut server = Dolt::start(&path, port).await.expect("the store again");
    assert_eq!(
        written(server.pool()).await,
        before,
        "the boot wrote before it stopped"
    );
    sqlx::query("RENAME TABLE role_lease_heartbeat_away TO role_lease_heartbeat")
        .execute(server.pool())
        .await
        .expect("the table is put back");
    // A row whose stamp does not parse is a renewal the boot cannot read either: left out,
    // its role would read as lapsed and the boot would go on.
    sqlx::query(
        "INSERT INTO role_lease_heartbeat (role, moment, written_at) VALUES ('role:alpha', 'm', 'not a stamp')",
    )
    .execute(server.pool())
    .await
    .expect("the row is written");
    server.stop().await;

    let refused = jojobot::wiring::boot_store(&path, port, Clock::Real).await;
    let Err(error) = refused else {
        panic!("a boot that cannot parse a renewal must stop");
    };
    let said = format!("{error:#}");
    assert!(
        said.contains("role:alpha") && said.contains("not a stamp"),
        "the stop names the row that cannot be read: {said}"
    );

    let mut server = Dolt::start(&path, port).await.expect("the store again");
    assert_eq!(
        written(server.pool()).await,
        before,
        "the boot wrote before it stopped on the row"
    );
    sqlx::query("DELETE FROM role_lease_heartbeat WHERE role = 'role:alpha'")
        .execute(server.pool())
        .await
        .expect("the row is taken away");
    server.stop().await;

    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the same store boots once the table can be read");
    let after = written(booted.store.pool()).await;
    let mut store = booted.store;
    store.stop().await;
    assert!(
        after.0 > before.0,
        "the boot had events to append, so the count above could have moved"
    );
}
