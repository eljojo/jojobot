//! **A boot names each stored row that sits at a handle the build supplies**, and
//! serves on (rule 508). The stored row answers there, so the operator is told
//! which of their things a later build came to share a name with.
//!
//! **A test binary of its own.** `tracing` keeps one answer for the whole
//! process on whether any subscriber reads a log line, so a case beside this one
//! with no subscriber could settle it and lose the line this case counts.

use std::sync::{Arc, Mutex};

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port, scratch_path};
use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{Boot, Entity, EntityId, EntityKind, NewEntity};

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

fn supplied_view(handle: &str) -> Provision {
    Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: EntityId(handle.into()),
            kind: EntityKind::VIEW,
            name: handle.into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Boot::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::new(),
    )
}

/// **The stored row at a supplied handle is named once, and a supplied handle
/// with no row under it is not named.** Sabotage: the boot names every supplied
/// record, or none.
#[tokio::test]
async fn a_boot_names_the_stored_row_under_a_supplied_handle_and_no_other() {
    let path = scratch_path("jojobot-boot-names-supplied");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let mut server = Dolt::start(&path, free_port())
        .await
        .expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");
    let world = jojobot_adapters::testing::TestStore::open(server.pool()).await;
    world
        .writes
        .add_entity(NewEntity::new(
            EntityId("view:loops".into()),
            "Stored Loops",
            "user-named",
        ))
        .await
        .expect("the operator's view is written through the log")
        .written()
        .expect("nothing supplies the handle yet");
    world.writer().drain().await;
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entity")
        .fetch_one(server.pool())
        .await
        .expect("the old entity table answers");
    assert_eq!(rows, 0, "the view exists only in the log");

    let kept = Kept::default();
    let guard = tracing::subscriber::set_default(jojobot::logging::logging(
        kept.clone(),
        false,
        jojobot::logging::filter_for(None),
    ));
    jojobot::wiring::open_provisioned(
        &world.reads,
        Provisions::new(vec![
            supplied_view("view:loops"),
            supplied_view("view:colleagues"),
        ]),
    )
    .expect("a stored row at a supplied handle does not stop the boot");
    drop(guard);

    let log = String::from_utf8(kept.0.lock().expect("log buffer").clone()).expect("utf8");
    assert_eq!(
        log.lines()
            .filter(|line| line.contains("view:loops"))
            .count(),
        1,
        "{log}"
    );
    assert!(!log.contains("view:colleagues"), "{log}");

    server.stop().await;
    drop(scratch);
}
