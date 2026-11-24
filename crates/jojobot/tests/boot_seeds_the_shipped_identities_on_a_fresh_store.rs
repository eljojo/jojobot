//! **A fresh store boots and seeds the identities this build ships.** The startup
//! passes create `bot:assistant`, `bot:defrag` and `topic:instance` over the claims
//! State, and an entity is admitted against the kinds that State declares. A log
//! begun with no kind object refuses all three, and the boot says so in a warning
//! and goes on, so the case reads the log the binary writes and the entities.
//!
//! **A test binary of its own.** `boot_store` seeds the process-wide kind set on
//! success, and a case running beside this one would see it already loaded.

use std::sync::{Arc, Mutex};

use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, kinds};

use jojobot_adapters::testing::{Scratch, free_port};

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

#[tokio::test]
async fn a_fresh_store_boots_and_seeds_the_shipped_identities() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-boot-seeds-identities");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());

    let kept = Kept::default();
    let guard = tracing::subscriber::set_default(jojobot::logging::logging(
        kept.clone(),
        false,
        jojobot::logging::filter_for(None),
    ));
    let booted = jojobot::wiring::boot_store(&path, free_port(), Clock::Real)
        .await
        .expect("the boot stands");
    drop(guard);

    let text = String::from_utf8(kept.0.lock().expect("log buffer").clone()).expect("utf8");
    assert!(!text.contains("NOT SEEDED"), "a seed was refused:\n{text}");
    let held = booted
        .memory
        .list_entities(None)
        .await
        .expect("the entities can be listed");
    for handle in ["bot:assistant", "bot:defrag", "topic:instance"] {
        let id = EntityId(handle.into());
        assert!(
            held.iter().any(|entity| entity.id == id),
            "{handle} was not seeded:\n{text}"
        );
    }

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
    kinds::load_shipped();
}
