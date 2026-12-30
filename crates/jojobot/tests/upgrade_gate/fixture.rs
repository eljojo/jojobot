//! The cases that read the store the last deployed release recorded. `UPGRADE_FIXTURE_DIR`
//! names it, so the bar finds every case that needs it by this module's prefix.
use super::*;
#[path = "everything.rs"]
mod everything;
#[path = "freeze.rs"]
mod freeze;
#[path = "recorded_answers.rs"]
mod recorded_answers;
#[path = "rewritten_claim.rs"]
mod rewritten_claim;

#[tokio::test]
async fn the_current_binary_boots_on_the_last_deployed_store() {
    boots_on_a_store_filled_by(&fixture_dir(), "last-deployed").await;
}
#[test]
fn the_recording_carries_the_deployed_surfaces_field_oracle() {
    let directory = fixture_dir();
    let path = std::path::Path::new(&directory).join("served_fields.json");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("deployed surface oracle {}: {error}", path.display()));
    let oracle: serde_json::Value =
        serde_json::from_slice(&bytes).expect("the deployed surface oracle is JSON");
    assert_recorded_field_inventory(&oracle);
    let handles = oracle["handles"]
        .as_array()
        .expect("the seed handle inventory");
    let fields = oracle["fields"]
        .as_array()
        .expect("the served field values");
    assert!(handles.len() >= 5, "the recording inventories its seeds");
    assert!(
        fields.len() >= 5,
        "the recording compares actual field values"
    );
    assert!(
        handles
            .iter()
            .any(|handle| handle == "thing:upgrade-fixture-archived")
    );
    assert!(handles.iter().any(|handle| handle == "thing:recorded-twin"));
    assert!(
        fields.iter().any(|field| {
            field[0] == "role:upgrade-fixture-holder"
                && field[1] == "claimed_at"
                && field[3]
                    .as_str()
                    .is_some_and(|address| address.starts_with("role:upgrade-fixture-holder#"))
        }),
        "the role moment keeps its immutable claim address"
    );
    for field in fields {
        let tuple = field
            .as_array()
            .expect("a handle, key, served value and optional claim");
        assert_eq!(tuple.len(), 4);
        assert!(tuple[..3].iter().all(|part| part.as_str().is_some()));
        assert!(tuple[3].is_null() || tuple[3].is_string());
        assert!(
            handles.contains(&tuple[0]),
            "a field belongs to an inventoried seed"
        );
    }
}
#[test]
fn an_ordinary_field_missing_from_the_deployed_oracle_is_refused() {
    let directory = fixture_dir();
    let (before, _) = fields_every_thing_holds(&directory, 0);
    assert!(
        before.len() > 5,
        "the recording has an ordinary field to lose"
    );
    let mut oracle: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(&directory).join("served_fields.json")).unwrap(),
    )
    .unwrap();
    let fields = oracle["fields"].as_array_mut().unwrap();
    let at = fields
        .iter()
        .position(|field| field[3].is_null() && !field[0].as_str().unwrap().starts_with("role:"))
        .expect("the actual recording has an ordinary field");
    let removed = fields.remove(at);
    assert!(fields.len() >= 5);
    assert!(fields.iter().any(|field| {
        field[0] == "role:upgrade-fixture-holder"
            && field[1] == "claimed_at"
            && field[3].is_string()
    }));
    let scratch = Scratch::new("upgrade-field-oracle");
    std::fs::write(
        scratch.0.join("served_fields.json"),
        serde_json::to_vec(&oracle).unwrap(),
    )
    .unwrap();
    assert!(
        std::panic::catch_unwind(|| { fields_every_thing_holds(scratch.0.to_str().unwrap(), 0) })
            .is_err(),
        "the field reader accepted a recording that lost {removed}"
    );
}

/// **The boot the next release really makes, and what it serves**: the recording
/// keeps the log and the snapshot the last deployed build left, with the restore's
/// seeds appended after them, so the head loads them, imports nothing and serves.
/// Every other case restores a store the claims import has not read, which is the
/// store those cases were written for; this one boots over what production has. The
/// boot is held to the gate's account of itself (no unexpected warning, no error, a
/// storage check that ran and found nothing), and every value the old store held is
/// read back through the served surface, as the headline cases read them.
///
/// **One restore and one boot serve every check that needs this store as it stands**:
/// the run with a long history boots in time, and the pointers at records the build
/// supplies read back. A restore and a boot are the slow part of a case, so a new check
/// that changes nothing before the boot belongs here and not in a case of its own.
#[tokio::test]
async fn the_current_binary_boots_quiet_over_the_recording_with_its_log_and_snapshot() {
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        held_before,
        ..
    } = restore_a_fixture(&fixture_dir(), "log-and-snapshot").await;
    assert_the_recording_holds_a_long_run(&state_dir, store_port).await;
    assert!(
        held_before
            .iter()
            .any(|field| field.handle == FOLD_HOLDER && field.key == "looks_at"),
        "recorded at {git_ref}: the recording holds a reference field at a supplied record"
    );
    let logged = read_the_ledger_the_log_holds(&state_dir, store_port, &git_ref).await;
    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("connecting to the current binary");
    assert_every_thing_holds_what_it_held(&surface, &git_ref, &held_before).await;
    assert_the_pointers_at_supplied_records_read_back(&surface, &git_ref).await;
    surface.finish().await;
    booted.stop().await;
    assert_the_log_alone_answers_the_old_ledger(&state_dir, store_port, &git_ref, &logged).await;
    drop(scratch);
}
#[tokio::test]
async fn the_last_deployed_store_recorded_six_hours_earlier_reads_back() {
    boots_on_a_store_recorded_earlier(&fixture_dir(), "last-deployed-aged-hours", 6).await;
}

#[tokio::test]
async fn a_recording_with_a_compressed_snapshot_restores_its_bytes() {
    let restored = restore_a_fixture(&fixture_dir(), "compressed-recording").await;
    let booted = boot_current(&restored.state_dir, restored.store_port, &restored.git_ref).await;
    booted.stop().await;
    let mut source = open_the_store(&restored.state_dir, restored.store_port).await;
    let body: Vec<u8> = sqlx::query_scalar("SELECT body FROM log_snapshot")
        .fetch_one(source.pool())
        .await
        .unwrap();
    assert!(std::str::from_utf8(&body).is_err());
    source.stop().await;
    let dump = dump_store(&restored.state_dir).await;
    assert!(std::str::from_utf8(&dump).is_err());
    let destination = Scratch(jojobot_adapters::testing::scratch_path(
        "compressed-restore",
    ));
    std::fs::create_dir_all(&destination.0).unwrap();
    let path = destination.0.join("doltdump.sql");
    std::fs::write(&path, dump).unwrap();
    let mut store = open_the_store(&destination.0, free_port()).await;
    load_dump(store.port(), &dolt_home_in(&destination.0), &path).await;
    let read_back: Vec<u8> = sqlx::query_scalar("SELECT body FROM log_snapshot")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(read_back, body);
    store.stop().await;
}
#[tokio::test]
async fn the_last_deployed_store_recorded_three_days_earlier_reads_back() {
    boots_on_a_store_recorded_earlier(&fixture_dir(), "last-deployed-aged-days", 72).await;
}
