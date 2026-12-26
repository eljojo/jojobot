//! Every migration added after the deployed store needs both interrupted starts. The
//! pairs restore the rows store, which is older than every pair, so a pair stays
//! runnable after a deploy holds its migration.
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

// Each named pair restores the rows store and interrupts its new migration.
// When the rows store goes, the pairs it alone can run are removed and
// `deaths_beyond_the_last_release!` is invoked with none; nothing then calls this
// function, and the allow keeps that release from failing on dead code.
#[allow(dead_code)]
async fn a_death_inside_one_migration(version: &str, how: Interruption) {
    use jojobot_adapters::dolt::migrate::{leave_interrupted, shipped_versions};
    assert!(
        shipped_versions().contains(&version),
        "unshipped death case: {version}"
    );
    let fixture = rows_fixture_dir();
    let label = format!("interrupted-{version}-{how:?}");
    // Keep the import so boot preparation leaves the interrupted schema to the binary.
    let restored = restore_a_fixture(&fixture, &label).await;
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
deaths_beyond_the_last_release!(kind_leaves => "0132_kind_leaves");

/// The migrations the store recorded in `fixture` holds.
async fn recorded_ledger(fixture: &str, label: &str) -> Vec<String> {
    let restored = restore_a_fixture(fixture, label).await;
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    let recorded: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migration")
        .fetch_all(store.pool())
        .await
        .expect("the cached recording's ledger reads");
    store.stop().await;
    recorded
}

#[tokio::test]
async fn every_migration_added_since_the_last_release_has_a_death_case() {
    use jojobot_adapters::dolt::migrate::shipped_versions;
    let recorded = recorded_ledger(&fixture_dir(), "interrupted-ledger").await;
    let uncovered: Vec<_> = shipped_versions()
        .into_iter()
        .filter(|version| !recorded.iter().any(|seen| seen == version))
        .filter(|version| !DEATH_VERSIONS.contains(version))
        .collect();
    assert!(
        uncovered.is_empty(),
        "each migration beyond the last-release ledger needs both death states: \
         add a named pair for {uncovered:?}"
    );
    let rows = recorded_ledger(&rows_fixture_dir(), "interrupted-rows-ledger").await;
    let held: Vec<_> = DEATH_VERSIONS
        .iter()
        .filter(|version| rows.iter().any(|seen| seen == *version))
        .collect();
    assert!(
        held.is_empty(),
        "the rows store already holds {held:?}: remove those pairs"
    );
}
