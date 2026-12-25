//! **A backup made before release 9.3.6 reaches this build through it.** This
//! build reads no old table, so release 9.3.6 starts over the restored store
//! first. `scripts/prove-old-backup` runs the case in CI with the recording of
//! release 9.3.5 and the real release 9.3.6.
use super::*;

#[tokio::test]
#[ignore = "run through scripts/prove-old-backup, never by `make check`"]
async fn an_old_backup_reads_back_after_release_9_3_6_and_this_build() {
    let middle = std::path::PathBuf::from(
        std::env::var("OLD_BACKUP_MIDDLE_BINARY")
            .expect("the script names the binary of release 9.3.6"),
    );
    let fixture = fixture_dir().join("rows-store");
    let restored = restore_a_fixture(&fixture, "old-backup").await;
    for _ in 0..2 {
        boot_binary(
            &middle,
            &restored.state_dir,
            restored.store_port,
            &restored.git_ref,
        )
        .await
        .stop()
        .await;
    }
    boots_on_a_restored_store(&fixture, restored).await;
}
