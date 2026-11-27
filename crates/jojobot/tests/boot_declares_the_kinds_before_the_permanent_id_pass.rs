//! **A boot over a store whose log was begun before the State held kind objects declares
//! the kinds before the pass that parses old mail against them.** The permanent-id pass
//! reads the kind set from the State, and a log with no kind object gave it an empty set,
//! so the pass failed at every boot over such a store. The kinds a caller declared in the
//! kind table reach the State in the same step.
//!
//! **A test binary of its own.** `boot_store` loads the process-wide kind set,
//! and a case running beside this one would see it already loaded.

use std::sync::{Arc, Mutex};

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::types::{Field, Origin, ValueType};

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
async fn a_boot_declares_the_kinds_before_the_permanent_id_pass_reads_them() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-kinds-before-ids");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let port = free_port();

    let mut seeding = Dolt::start(&path, port).await.expect("the store comes up");
    migrate::run(seeding.pool()).await.expect("the schema");
    // The log is begun, so the import is done, and it holds no kind object: the shape of a
    // log written before the State held kinds.
    jojobot_adapters::testing::begin_fresh_log(seeding.pool()).await;
    jojobot_adapters::testing::legacy::seed_kind_row(
        seeding.pool(),
        "walrus",
        Origin::Declared,
        &[Field::new("tusks", ValueType::Number)],
    )
    .await
    .expect("the caller's kind lands in the table, as an older release left it");
    seeding.stop().await;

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
        !text.contains("PERMANENT-ID MIGRATION"),
        "the permanent-id pass met no kind set:\n{text}"
    );
    let declared = booted
        .reads
        .declared_kinds()
        .await
        .expect("the State's kinds read");
    assert!(
        declared.contains(&("walrus".to_string(), Origin::Declared)),
        "the caller's kind reached the State: {declared:?}"
    );
    assert!(
        declared.iter().any(|(token, _)| token == "work"),
        "the shipped kinds are declared: {declared:?}"
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
