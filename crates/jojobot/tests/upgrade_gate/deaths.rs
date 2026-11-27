//! Every migration added after the deployed store needs both interrupted starts.
use super::*;
use jojobot_adapters::dolt::migrate::Interruption;

macro_rules! deaths_beyond_the_last_release {
    ($($case:ident => $version:literal),* $(,)?) => {
        const DEATH_VERSIONS: &[&str] = &[$($version),*];
        $(mod $case {
            use super::*;

            #[tokio::test]
            async fn the_marker_stands_and_the_change_has_not_landed() {
                a_death_inside_one_migration($version, Interruption::BeforeTheChange).await;
            }

            #[tokio::test]
            async fn the_change_landed_and_the_ledger_row_is_missing() {
                a_death_inside_one_migration($version, Interruption::AfterTheChange).await;
            }

        })*
    };
}

// Each named pair restores the deployed fixture and interrupts its new migration.
// Once the deployed ledger holds every migration, the pairs below are removed and
// `deaths_beyond_the_last_release!` is invoked with none; nothing then calls this
// function, and the allow keeps that release from failing on dead code.
#[allow(dead_code)]
async fn a_death_inside_one_migration(version: &str, how: Interruption) {
    use jojobot_adapters::dolt::migrate::{leave_interrupted, shipped_versions};
    assert!(
        shipped_versions().contains(&version),
        "unshipped death case: {version}"
    );
    let fixture = fixture_dir();
    let label = format!("interrupted-{version}-{how:?}");
    // Keep the import so boot preparation leaves the interrupted schema to the binary.
    let restored = restore_a_fixture_keeping_the_log(&fixture, &label).await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    leave_interrupted(store.pool(), version, how)
        .await
        .unwrap_or_else(|e| panic!("leaving {version} interrupted ({how:?}): {e}"));
    let begun: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration_begun")
        .fetch_all(store.pool())
        .await
        .expect("the marker table reads");
    assert!(
        begun.iter().any(|seen| seen == version),
        "{version} {how:?}: {begun:?}"
    );
    let ledger: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(store.pool())
        .await
        .expect("the ledger reads");
    assert!(
        !ledger.iter().any(|seen| seen == version),
        "{version} {how:?}: already recorded"
    );
    store.stop().await;
    boots_on_a_restored_store(&fixture, restored).await;
}

// Add a named pair here with each migration introduced beyond the cached
// store's ledger.
deaths_beyond_the_last_release!(
    ledger_rows_unparsed => "0127_ledger_rows_unparsed",
    request_receipt_leaves => "0128_request_receipt_leaves",
    request_part_leaves => "0129_request_part_leaves",
    app_write_leaves => "0130_app_write_leaves",
    event_log_batch_checksum => "0131_event_log_batch_checksum",
);

#[tokio::test]
async fn every_migration_added_since_the_last_release_has_a_death_case() {
    use jojobot_adapters::dolt::migrate::shipped_versions;
    let restored = restore_a_fixture(&fixture_dir(), "interrupted-ledger").await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    let recorded: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(store.pool())
        .await
        .expect("the cached recording's ledger reads");
    store.stop().await;
    let beyond: Vec<_> = shipped_versions()
        .into_iter()
        .filter(|version| !recorded.iter().any(|seen| seen == version))
        .collect();
    assert_eq!(
        beyond, DEATH_VERSIONS,
        "each migration beyond the last-release ledger needs both death states: \
         add the missing version's named pair; remove pairs the deployed store already holds"
    );
}
