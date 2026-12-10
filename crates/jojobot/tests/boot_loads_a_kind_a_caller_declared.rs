//! **A boot over a store that holds a kind a caller declared, and a thing of that
//! kind, reads the thing and parses its handle.** The process parses a handle
//! against its kind set, and the build's list names only the shipped kinds. The
//! preceding release placed caller kinds in the log. The boot loads them before
//! its first read of a stored row, then serves them from the claims State.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use std::sync::{Arc, Mutex};

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::types::{Field, Origin, ValueType};
use jojobot_domain::memory::{EntityId, NewEntity, kinds};

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Kept {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Kept {
    type Writer = Kept;
    fn make_writer(&'a self) -> Kept {
        self.clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boot_loads_a_kind_a_caller_declared_before_it_reads_a_stored_row_of_it() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-caller-kind");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    jojobot_adapters::testing::legacy_import_tables(seeding.pool())
        .await
        .expect("the recorded legacy tables");
    // The log is begun before the rows land: a fresh log refuses a store that holds rows.
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_declaration_rows(
        seeding.pool(),
        "walrus",
        Origin::Declared,
        &[Field::new("tusks", ValueType::Number)],
    )
    .await
    .expect("the preceding declaration keys land");
    // The seeder parses the handle it writes, so this process has to have seen the kind
    // declared. The interner only grows, so this case cannot show the boot interning it:
    // it shows the boot declares the caller's kind in the State and reads the row.
    kinds::intern_declared(["walrus"]);
    // **A thing of the caller's kind, stored before this process started.** The check
    // that opens the boot reads every stored row, and reading one parses its handle.
    jojobot_adapters::testing::legacy::seed_kind_in_log(seeding.pool(), "walrus", Origin::Declared)
        .await
        .expect("the preceding release kind event");
    {
        let world = jojobot_adapters::testing::TestStore::over_begun_log(
            seeding.pool(),
            Arc::new(
                jojobot_adapters::dolt::memory::DoltMemory::open(seeding.pool().clone())
                    .journaled(),
            ),
        )
        .await;
        world
            .writes
            .add_entity(NewEntity::new(
                EntityId("walrus:morsel".into()),
                "Morsel",
                "test",
            ))
            .await
            .expect("the preceding process writes")
            .written()
            .expect("admitted");
        world.writer().drain().await;
    }
    seeding.stop().await;
    // A new process starts with no kinds loaded.

    let kept = Kept::default();
    let guard = tracing::subscriber::set_default(jojobot::logging::logging(
        kept.clone(),
        false,
        jojobot::logging::filter_for(None),
    ));
    let booted = jojobot::wiring::boot_store(&path, port, Clock::Real)
        .await
        .expect("the boot stands");
    drop(guard);

    let text = String::from_utf8(kept.0.lock().expect("log buffer").clone()).expect("utf8");
    assert!(
        !text.contains("NOT CHECKED"),
        "the check of stored rows under supplied handles ran to the end: {text}"
    );
    // **The startup passes seed the shipped identities over a log that holds the
    // caller's kind too**: the kinds reach the State before the passes run.
    assert!(!text.contains("NOT SEEDED"), "a seed was refused:\n{text}");
    let held = booted
        .reads
        .list_entities(None)
        .await
        .expect("the entities can be listed");
    for handle in [
        "bot:assistant",
        "bot:defrag",
        "topic:instance",
        "walrus:morsel",
    ] {
        assert!(
            held.iter().any(|entity| entity.id.as_str() == handle),
            "{handle} is not held after the boot:\n{text}"
        );
    }
    assert!(
        kinds::all().iter().any(|held| held == "walrus"),
        "the set the boot left holds the caller's kind: {:?}",
        kinds::all()
    );
    assert!(
        EntityId("walrus:morsel".into()).kind().is_some(),
        "a handle of the caller's kind parses"
    );
    assert!(
        kinds::all().iter().any(|held| held == "work"),
        "the shipped kinds stay in the set"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
