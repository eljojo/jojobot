//! **A backup made before release 9.3.6 reaches this build through it.** This
//! build reads no old table, so release 9.3.6 starts over the restored store
//! first. `scripts/prove-old-backup` runs these cases in CI with the two
//! recordings of release 9.3.5 and the real release 9.3.6.
use super::*;
use jojobot_domain::session::SessionState;

/// The binary of release 9.3.6, which the script builds.
fn middle_binary() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var("OLD_BACKUP_MIDDLE_BINARY")
            .expect("the script names the binary of release 9.3.6"),
    )
}

/// Start release 9.3.6 over the store, stop it and start it again. Returns what the
/// first start logged.
async fn through_release_9_3_6(restored: &Restored) -> Vec<String> {
    let middle = middle_binary();
    let mut first = Vec::new();
    for start in 0..2 {
        let booted = boot_binary(
            &middle,
            &restored.state_dir,
            restored.store_port,
            &restored.git_ref,
        )
        .await;
        if start == 0 {
            first.clone_from(&booted.log);
        }
        booted.stop().await;
    }
    first
}

#[tokio::test]
#[ignore = "run through scripts/prove-old-backup, never by `make check`"]
async fn an_old_backup_reads_back_after_release_9_3_6_and_this_build() {
    let fixture = rows_fixture_dir();
    let restored = restore_a_fixture(&fixture, "old-backup").await;
    through_release_9_3_6(&restored).await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    old_rows::the_log_holds_every_row(store.pool(), Some(&fixture)).await;
    store.stop().await;
    boots_on_a_restored_store(&fixture, restored).await;
}

/// One statement that changes exactly one row of the old tables.
async fn one_row(pool: &sqlx::MySqlPool, statement: &'static str) {
    let changed = sqlx::query(statement)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .rows_affected();
    assert_eq!(changed, 1, "{statement}");
}

/// **The shapes of a store older than the tables that record a history.** Nothing
/// was filled in for the rows that stood when those tables came.
async fn add_the_old_shapes(pool: &sqlx::MySqlPool) {
    // A processed message with no history row.
    one_row(
        pool,
        "INSERT INTO message (id, mailbox, ordinal, body, sender, sent_at, state)
         SELECT 'oldnohistory', mailbox, ordinal + 1000000, 'alpha', sender, sent_at, 'processed'
         FROM message ORDER BY ordinal DESC, id LIMIT 1",
    )
    .await;
    // A push with a count of failed tries and no row for them.
    one_row(
        pool,
        "INSERT INTO push_outbox
             (message_id, state, enqueued_at, attempts, next_attempt_at, finished_at)
         SELECT id, 'abandoned', sent_at, 3, sent_at, sent_at
         FROM message WHERE id = 'oldnohistory'",
    )
    .await;
    // A journal entry with no recorded wording.
    one_row(
        pool,
        "INSERT INTO journal_entry (session, id, ordinal, at, text, closing)
         SELECT id, 'oldnowording', 1, started_at, 'alpha', FALSE
         FROM session WHERE id = 'keyless-live'",
    )
    .await;
    // A run with a served total and no day.
    one_row(
        pool,
        "UPDATE session SET served_chars = 500 WHERE id = 'keyless-void-open'",
    )
    .await;
}

/// The second recording of release 9.3.5 holds sessions with no key and a change
/// row with no kind and no time. This case adds the other old shapes to it.
#[tokio::test]
#[ignore = "run through scripts/prove-old-backup, never by `make check`"]
async fn an_old_backup_with_the_old_row_shapes_reads_back() {
    let recorded = std::path::PathBuf::from(rows_fixture_dir());
    let keyless = Scratch::new("upgrade-keyless-recording");
    for (from, to) in [
        ("keyless_dump.sql", "doltdump.sql"),
        ("ref.txt", "ref.txt"),
        ("role_holder.txt", "role_holder.txt"),
        ("served_fields.json", "served_fields.json"),
    ] {
        std::fs::copy(recorded.join(from), keyless.0.join(to))
            .unwrap_or_else(|error| panic!("the recording holds no {from}: {error}"));
    }
    let restored = restore_a_fixture(keyless.0.to_str().unwrap(), "keyless-sessions").await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    add_the_old_shapes(store.pool()).await;
    store.stop().await;

    let first = through_release_9_3_6(&restored).await;
    let cards = [
        "keyless-live",
        "keyless-void",
        "keyless-open",
        "keyless-void-open",
    ];
    for card in cards {
        assert!(
            first
                .iter()
                .any(|line| line.contains("holds no key") && line.contains(card)),
            "the start of release 9.3.6 did not name {card}: {first:?}"
        );
    }

    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    old_rows::the_log_holds_every_row(store.pool(), None).await;
    old_rows::a_pending_push_ends_after_its_window(store.pool()).await;
    store.stop().await;

    let booted = boot_current(&restored.state_dir, restored.store_port, &restored.git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to this build");
    assert_every_thing_holds_what_it_held(&surface, &restored.git_ref, &restored.held_before).await;
    surface.finish().await;
    let listed = listed_by_this_build(&booted, "kf06").await;
    booted.stop().await;

    // A change row with no kind and no moment: listed as the deployed build lists it.
    let recorded: Vec<serde_json::Value> = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(&rows_fixture_dir()).join("unrecorded_change_listing.json"),
        )
        .expect("the recording holds what the deployed build listed"),
    )
    .unwrap();
    println!("the deployed build listed: {recorded:?}");
    println!("this build lists: {listed:?}");
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert!(recorded[0].get("unreadable").is_none(), "{recorded:?}");
    assert_eq!(listed.len(), 1, "{listed:?}");
    for key in ["run", "state", "working_on", "started_at", "entry_count"] {
        assert_eq!(listed[0][key], recorded[0][key], "{key}");
    }
    assert!(listed[0].get("unreadable").is_none(), "{listed:?}");

    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    let runs = old_rows::logged_runs(store.pool()).await;
    let run = |card: &str| {
        jojobot_domain::log::sessions::session_by_card(
            &runs,
            &jojobot_domain::log::SessionCardId(card.into()),
        )
        .unwrap()
    };
    assert_eq!(run(cards[0]).state, SessionState::Abandoned);
    assert_eq!(run(cards[1]).state, SessionState::Abandoned);
    assert_eq!(run(cards[2]).state, SessionState::Wrapped);
    assert_eq!(run(cards[3]).state, SessionState::Wrapped);
    assert_eq!(run("keyless-void-offered").state, SessionState::Wrapped);
    assert!(cards.iter().all(|card| !run(card).takes_writes()));
    assert!(!run("keyless-void-offered").takes_writes());
    store.stop().await;
}

/// Every entry `list_runs` of the booted build holds under this run name.
async fn listed_by_this_build(booted: &Booted, run: &str) -> Vec<serde_json::Value> {
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to this build");
    let answer: serde_json::Value = serde_json::from_str(
        &surface
            .call(
                "start_here",
                serde_json::json!({"bot": "assistant", "brief": true, "resume": "new"}),
            )
            .await,
    )
    .unwrap();
    let sid = answer["session"]["sid"].clone();
    assert!(sid.is_string(), "{answer}");
    let mut found = Vec::new();
    let mut offset = 0;
    loop {
        let page: serde_json::Value = serde_json::from_str(
            &surface
                .call(
                    "list_runs",
                    serde_json::json!({"sid": sid, "limit": 100, "offset": offset}),
                )
                .await,
        )
        .unwrap();
        let runs = page["runs"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of runs: {page}"));
        found.extend(runs.iter().filter(|held| held["run"] == run).cloned());
        offset += runs.len() as u64;
        if runs.is_empty() || offset >= page["runs_total"].as_u64().unwrap() {
            break;
        }
    }
    surface.finish().await;
    found
}
