//! The active post-baseline drop and the store template boundary.

use super::*;
use crate::dolt::tests::free_port;
use crate::testing::Scratch;

async fn pending_kind_drop(label: &str) -> (Scratch, crate::dolt::Dolt, MySqlPool) {
    let scratch = Scratch::new(label);
    let store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .unwrap();
    let pool = store.database("pending").await.unwrap();
    apply_with(&pool, &BASELINE, &[]).await.unwrap();
    (scratch, store, pool)
}

/// A writer that can create the baseline but cannot drop a table reaches the SQL refusal.
#[tokio::test]
async fn a_refused_migration_is_refused_again_and_not_adopted() {
    let scratch = Scratch::new("migrate-refused-twice");
    let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .unwrap();
    let admin = store.database("refused").await.unwrap();
    sqlx::raw_sql("CREATE USER 'alpha'@'%'")
        .execute(&admin)
        .await
        .unwrap();
    sqlx::raw_sql(
        "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, ALTER, INDEX ON refused.* TO 'alpha'@'%'",
    )
    .execute(&admin)
    .await
    .unwrap();
    let pool = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_with(admin.connect_options().as_ref().clone().username("alpha"))
        .await
        .unwrap();
    for _ in 0..2 {
        let refused = run(&pool)
            .await
            .expect_err("the writer has no DROP privilege");
        assert!(
            matches!(&refused, MigrateError::Failed { version, .. } if version == "0132_kind_leaves"),
            "{refused}"
        );
        let versions: Vec<String> =
            sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
                .fetch_all(&admin)
                .await
                .unwrap();
        assert_eq!(
            versions,
            ["baseline-1"],
            "the completed predecessor stays and the failed drop is not recorded"
        );
        let markers: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
            .fetch_all(&admin)
            .await
            .unwrap();
        assert!(
            markers.is_empty(),
            "a refusal must not leave a recovery marker: {markers:?}"
        );
        assert!(object_exists(&admin, "kind").await.unwrap());
    }
    sqlx::raw_sql("GRANT DROP ON refused.* TO 'alpha'@'%'")
        .execute(&admin)
        .await
        .unwrap();
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
    let versions: Vec<String> =
        sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
            .fetch_all(&admin)
            .await
            .unwrap();
    assert_eq!(versions, ["0132_kind_leaves", "baseline-1"]);
    assert!(!object_exists(&admin, "kind").await.unwrap());
    pool.close().await;
    store.stop().await;
}

/// The post-cut runner must mark its own window before the drop can land.
#[tokio::test]
async fn the_start_marks_a_post_cut_migrations_window() {
    let (_scratch, mut store, pool) = pending_kind_drop("migrate-post-cut-window").await;
    sqlx::raw_sql("DROP TABLE schema_migration")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql("CREATE TABLE schema_migration (version VARCHAR(64) NOT NULL PRIMARY KEY, applied_at VARCHAR(48) NOT NULL, refuses INT NOT NULL)")
        .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO schema_migration (version, applied_at, refuses) VALUES ('baseline-1', '2026-01-01T00:00:00Z', 1)")
        .execute(&pool).await.unwrap();
    let refused = run(&pool)
        .await
        .expect_err("the drop lands but its ledger row is refused");
    assert!(
        matches!(refused, MigrateError::Failed { ref version, .. } if version == "0132_kind_leaves"),
        "{refused}"
    );
    assert!(
        !object_exists(&pool, "kind").await.unwrap(),
        "the statement landed before recording failed"
    );
    let markers: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        markers,
        ["0132_kind_leaves"],
        "the post-cut runner left its own marker"
    );
    sqlx::raw_sql("ALTER TABLE schema_migration DROP COLUMN refuses")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        run(&pool).await.unwrap().is_empty(),
        "the landed drop is recorded without reissuing it"
    );
    let versions: Vec<String> =
        sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(versions, ["0132_kind_leaves", "baseline-1"]);
    let markers: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(markers.is_empty());
    store.stop().await;
}

/// A migration must not commit pending changes into the store's history.
#[tokio::test]
async fn the_drops_make_no_dolt_commit() {
    let scratch = Scratch::new("drop-no-commit");
    let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .unwrap();
    let pool = store.database("uncommitted").await.unwrap();
    let log =
        || sqlx::query_scalar::<_, String>("SELECT commit_hash FROM dolt_log").fetch_all(&pool);
    let before = log().await.unwrap();
    apply_with(&pool, &BASELINE, &[]).await.unwrap();
    assert_eq!(log().await.unwrap(), before, "the baseline makes no commit");
    assert_eq!(run(&pool).await.unwrap(), ["0132_kind_leaves"]);
    assert_eq!(
        log().await.unwrap(),
        before,
        "the post-cut drop makes no commit"
    );
    store.stop().await;
}

/// A marker before the drop is not evidence that the table is already gone.
#[tokio::test]
async fn an_interruption_before_the_change_landed_applies_it() {
    let scratch = Scratch::new("migrate-interrupted-early");
    let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .unwrap();
    let pool = store.database("earlydeath").await.unwrap();
    leave_interrupted(&pool, "0132_kind_leaves", Interruption::BeforeTheChange)
        .await
        .unwrap();
    assert!(
        object_exists(&pool, "kind").await.unwrap(),
        "the interrupted drop has not landed"
    );
    let applied = run(&pool).await.unwrap();
    assert!(
        !object_exists(&pool, "kind").await.unwrap(),
        "the interrupted unlanded drop must execute"
    );
    assert_eq!(applied, ["0132_kind_leaves"]);
    let versions: Vec<String> =
        sqlx::query_scalar("SELECT version FROM schema_migration ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(versions, ["0132_kind_leaves", "baseline-1"]);
    let markers: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(markers.is_empty());
    store.stop().await;
}

/// A table in another database is not the table the drop checks.
#[tokio::test]
async fn a_probe_answers_about_the_object_it_was_handed() {
    let scratch = Scratch::new("migrate-probe-scope");
    let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let asked = store
        .database("asked")
        .await
        .expect("the database the probe is pointed at");
    let elsewhere = store
        .database("notasked")
        .await
        .expect("a second database on the same server");
    sqlx::raw_sql("CREATE TABLE kennel (name VARCHAR(32) NOT NULL PRIMARY KEY, owner VARCHAR(64))")
        .execute(&elsewhere)
        .await
        .expect("the other database's schema lands");
    sqlx::raw_sql("CREATE TABLE pet (name VARCHAR(32) NOT NULL PRIMARY KEY, owner VARCHAR(8), sound VARCHAR(64))")
        .execute(&asked)
        .await
        .expect("this database's schema lands");
    assert!(
        object_exists(&asked, "pet")
            .await
            .expect("the schema is readable"),
        "the table this database really holds",
    );
    assert!(
        !object_exists(&asked, "kennel")
            .await
            .expect("the schema is readable"),
        "a table of that name in another database is not this one's",
    );
    store.stop().await;
}

#[tokio::test]
async fn an_interrupted_drop_is_recognized_by_the_table_being_gone() {
    let scratch = Scratch::new("migrate-interrupted-drop");
    let path = scratch.0.clone();
    let mut store = crate::dolt::Dolt::start(&path, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("droppedpartway")
        .await
        .expect("a database of its own");

    // Everything up to the drop, applied normally.
    run(&pool).await.expect("the schema");
    // Then the drop is put back into the state a death in the window leaves:
    // the ledger row taken away, the marker committed, the table already
    // gone because the statement itself had succeeded.
    sqlx::query("DELETE FROM schema_migration WHERE version = ?")
        .bind("0132_kind_leaves")
        .execute(&pool)
        .await
        .expect("the ledger row goes");
    mark_begun(&pool, "0132_kind_leaves")
        .await
        .expect("the marker lands");

    let applied = run(&pool).await.expect("the start completes the schema");
    assert!(
        applied.is_empty(),
        "an interrupted drop that had landed is recorded, not re-issued: {applied:?}"
    );
    let recorded: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(&pool)
        .await
        .expect("the ledger is readable");
    assert!(
        recorded.iter().any(|v| v == "0132_kind_leaves"),
        "…and the ledger says so, so the next start asks nothing: {recorded:?}"
    );
    assert!(
        !object_exists(&pool, "kind")
            .await
            .expect("the schema is readable"),
        "the table stays gone — a recovery that put it back would be the drop undone"
    );

    store.stop().await;
}

/// **The start itself leaves the marker, and a later start heals from it.**
///
/// The other interrupted tests place the marker themselves, so they prove
/// what a start does with one and NOT that a start ever writes one. Both
/// pass unchanged on a build where `run` never marks anything at all —
/// which is the build where a real interruption leaves no marker and the
/// old permanent wedge is back.
///
/// So this drives the whole thing through `run` twice, with the window
/// forced open in between. A ledger the runner did not build refuses the
/// row that records a version; the ledger is created `IF NOT EXISTS`, so
/// it survives the start untouched and the recording step fails on it.
/// That is the production window exactly: the change applied, the record
/// of it lost. The process death is the only part being stood in for.
///
/// Then the ledger is repaired and the next start finishes the job, from a
/// marker no test wrote.
#[tokio::test]
async fn the_start_marks_the_window_it_can_be_interrupted_in() {
    let scratch = Scratch::new("migrate-marks-window");
    let path = scratch.0.clone();
    let mut store = crate::dolt::Dolt::start(&path, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("windowed")
        .await
        .expect("a database of its own");

    // A ledger that takes no rows: the recording step will fail on it.
    sqlx::raw_sql(
        "CREATE TABLE schema_migration (
                 version    VARCHAR(64) NOT NULL PRIMARY KEY,
                 applied_at VARCHAR(48) NOT NULL,
                 refuses    INT         NOT NULL
             )",
    )
    .execute(&pool)
    .await
    .expect("the unwritable ledger lands");

    let interrupted = run(&pool).await;
    assert!(
        matches!(&interrupted, Err(MigrateError::Failed { version, .. }) if version == "baseline-1"),
        "the recording step must fail on a ledger that refuses the row: {interrupted:?}"
    );

    let logged = crate::log_capture::log_sink().text();
    assert!(
        logged.contains("baseline-1") && logged.contains("refuses"),
        "{logged}"
    );
    assert!(
        sqlx::query_scalar::<_, String>("SELECT version FROM schema_migration")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
    // The window, as the start left it: the change applied…
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE()",
    )
    .fetch_all(&pool)
    .await
    .expect("the schema is readable");
    assert!(
        tables.iter().any(|t| t == "entity"),
        "the interrupted migration's change applied: {tables:?}"
    );

    // …and the marker THE START wrote still standing over it.
    let markers: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(&pool)
        .await
        .expect("the marker table is readable");
    assert_eq!(
        markers,
        vec!["baseline-1".to_string()],
        "the start marks the window before the change, or nothing can heal it later"
    );

    // Repair the ledger and start again. Nothing here writes a marker —
    // the one the first start left is what the recovery runs on.
    sqlx::raw_sql("DROP TABLE schema_migration")
        .execute(&pool)
        .await
        .expect("the unwritable ledger goes");

    let applied = run(&pool)
        .await
        .expect("the next start completes the schema");
    assert_eq!(
        applied,
        vec!["0132_kind_leaves"],
        "the interrupted version is healed rather than re-applied"
    );

    let recorded: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(&pool)
        .await
        .expect("the ledger is readable");
    assert_eq!(
        recorded.len(),
        2,
        "and every version is recorded, the healed one included: {recorded:?}"
    );

    // The baseline is complete and takes data after recovery.
    sqlx::query("INSERT INTO entity (id, kind, name, source, boot, prose) VALUES ('thing:alpha', 'thing', 'Alpha', 'fixture', 'on-demand', '')")
        .execute(&pool).await.expect("the recovered entity table");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM event_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    store.stop().await;
}

/// **The runner leaves a derived table ignored, whatever rule the store held for it.** A rule
/// that says the table is not ignored would let a mark commit it, so the runner states the rule
/// as ignored, and states it again on every start. A rule written by hand as `false` is the
/// case an insert that leaves an existing row alone would miss.
#[tokio::test]
async fn the_runner_makes_the_snapshot_table_ignored_over_a_rule_that_said_it_is_not() {
    let scratch = Scratch::new("migrate-ignore-rule");
    let mut store = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    sqlx::query("INSERT INTO dolt_ignore VALUES ('log_snapshot', false)")
        .execute(store.pool())
        .await
        .expect("a rule that says the table is not ignored");

    run(store.pool()).await.expect("the schema moves");

    let ignored: bool =
        sqlx::query_scalar("SELECT ignored FROM dolt_ignore WHERE pattern = 'log_snapshot'")
            .fetch_one(store.pool())
            .await
            .expect("the rule reads");
    assert!(ignored, "the table is left unignored");
    store.stop().await;
}

/// **A schema fingerprint** — every table, its columns (name, declared
/// type, nullability) and its indexes, read from `information_schema`
/// and rendered in a fixed order. Two databases fingerprint identically
/// only when their schemas actually agree; this is what a comparison
/// between a copied store and a freshly migrated one is built on.
pub(crate) async fn schema_fingerprint(pool: &MySqlPool) -> String {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = DATABASE() ORDER BY table_name",
    )
    .fetch_all(pool)
    .await
    .expect("tables readable");
    let mut out = String::new();
    for table in &tables {
        out.push_str(table);
        out.push('\n');
        let columns: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT column_name, column_type, is_nullable FROM information_schema.columns \
                 WHERE table_schema = DATABASE() AND table_name = ? ORDER BY column_name",
        )
        .bind(table)
        .fetch_all(pool)
        .await
        .expect("columns readable");
        for (name, ty, nullable) in columns {
            out.push_str(&format!("  {name} {ty} {nullable}\n"));
        }
        let indexes: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT index_name, column_name, non_unique FROM information_schema.statistics \
                 WHERE table_schema = DATABASE() AND table_name = ? \
                 ORDER BY index_name, seq_in_index",
        )
        .bind(table)
        .fetch_all(pool)
        .await
        .expect("indexes readable");
        for (name, col, unique) in indexes {
            out.push_str(&format!("  idx {name} {col} {unique}\n"));
        }
    }
    out
}

/// Copy a directory tree, the way a template room copies its store —
/// used here to prove the copy is schema-safe, before anything in
/// `jojobot-exercise` relies on it being so.
fn copy_dir_all(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

/// 🚨 **The assertion standing between the template-copy optimisation and
/// a suite that lies quietly.** A room built from a copied, pre-migrated
/// store must read the same schema as a room migrated fresh — this is
/// what jojobot-exercise's template mechanism rests on, proven at the
/// layer where it is actually true rather than assumed from the layer
/// above.
///
/// **Both halves.** A copy of the whole chain fingerprints identically to
/// a fresh run of the whole chain — the positive a template copy needs.
/// A copy of a store built from a SHORT chain fingerprints differently —
/// the negative that proves the comparison is not vacuously true: a
/// stale or truncated template would be caught here, not discovered
/// later as a suite quietly testing the wrong schema.
#[tokio::test]
async fn a_copied_migrated_store_fingerprints_identically_to_a_fresh_one() {
    let scratch_whole = Scratch::new("migrate-copy-whole");
    let path_whole = scratch_whole.0.clone();
    let mut store_whole = crate::dolt::Dolt::start(&path_whole, free_port())
        .await
        .expect("the whole-chain store comes up");
    let pool_whole = store_whole
        .database("copywhole")
        .await
        .expect("a database of its own");
    run(&pool_whole).await.expect("the whole chain applies");
    let print_whole = schema_fingerprint(&pool_whole).await;
    store_whole.stop().await;

    // The copy: a fresh directory, populated from the whole-chain
    // store's own files rather than migrated — what a template room
    // does, at the layer where it actually happens.
    let scratch_copy = Scratch::new("migrate-copy-of-whole");
    let path_copy = scratch_copy.0.clone();
    copy_dir_all(&path_whole, &path_copy).expect("the store directory copies");
    let mut store_copy = crate::dolt::Dolt::start(&path_copy, free_port())
        .await
        .expect("the copy comes up without re-migrating");
    let pool_copy = store_copy
        .database("copywhole")
        .await
        .expect("the copy already has its database");
    let print_copy = schema_fingerprint(&pool_copy).await;
    assert_eq!(
        print_whole, print_copy,
        "a copy of a fully migrated store must fingerprint identically to the store it was \
             copied from, or a template room silently serves a different schema than a fresh one",
    );
    store_copy.stop().await;

    // The negative: a store built from a chain short its last
    // migration, copied the same way. Its fingerprint must differ from
    // the whole chain's, or this comparison cannot catch a stale or
    // truncated template.
    let scratch_short = Scratch::new("migrate-copy-short");
    let path_short = scratch_short.0.clone();
    let mut store_short = crate::dolt::Dolt::start(&path_short, free_port())
        .await
        .expect("the short-chain store comes up");
    let pool_short = store_short
        .database("copyshort")
        .await
        .expect("a database of its own");
    // The first post-cut drop changes the recorded schema.
    let cut = MIGRATIONS
        .iter()
        .position(|migration| migration.version == "0132_kind_leaves")
        .unwrap();
    apply_with(&pool_short, &BASELINE, &MIGRATIONS[..cut])
        .await
        .expect("the baseline without the post-cut drop");
    store_short.stop().await;

    let scratch_copy_short = Scratch::new("migrate-copy-of-short");
    let path_copy_short = scratch_copy_short.0.clone();
    copy_dir_all(&path_short, &path_copy_short).expect("the short store directory copies");
    let mut store_copy_short = crate::dolt::Dolt::start(&path_copy_short, free_port())
        .await
        .expect("the copy of the short store comes up");
    let pool_copy_short = store_copy_short
        .database("copyshort")
        .await
        .expect("the copy already has its database");
    let print_copy_short = schema_fingerprint(&pool_copy_short).await;
    assert_ne!(
        print_whole, print_copy_short,
        "a copy of a store built from a short migration chain fingerprinted identically to \
             the whole chain, so this comparison cannot actually catch a stale template",
    );
    store_copy_short.stop().await;
}

#[tokio::test]
async fn kind_drop_refuses_a_caller_kind_missing_from_the_log() {
    let scratch = Scratch::new("kind-drop-guard");
    let mut server = crate::dolt::Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store");
    let pool = server.database("alpha").await.expect("a database");
    let at = MIGRATIONS
        .iter()
        .position(|m| m.version == "0132_kind_leaves")
        .expect("the drop");
    apply_with(&pool, &BASELINE, &MIGRATIONS[..at])
        .await
        .expect("the preceding schema");
    sqlx::query("INSERT INTO kind (token, origin) VALUES ('walrus', 'declared')")
        .execute(&pool)
        .await
        .expect("the row an older release wrote");
    let drop = &MIGRATIONS[at..];
    let refused = apply_with(&pool, &BASELINE, drop)
        .await
        .expect_err("the kind must not be lost");
    assert!(refused.to_string().contains("walrus"), "{refused}");
    assert!(object_exists(&pool, "kind").await.expect("the table reads"));
    let writer = crate::writer::Writer::default();
    crate::claims_import::begin_a_fresh_log(
        &writer,
        &pool,
        &Default::default(),
        jiff::Timestamp::UNIX_EPOCH,
    )
    .await
    .expect("the baseline boot begins the claims log without legacy tables");
    writer.drain().await;
    std::mem::drop(writer);
    crate::testing::legacy::seed_kind_in_log(
        &pool,
        "walrus",
        jojobot_domain::memory::types::Origin::Declared,
    )
    .await
    .expect("the preceding release imports the kind");
    apply_with(&pool, &BASELINE, drop)
        .await
        .expect("the log now protects the kind");
    assert!(!object_exists(&pool, "kind").await.expect("the table reads"));
    server.stop().await;
}
