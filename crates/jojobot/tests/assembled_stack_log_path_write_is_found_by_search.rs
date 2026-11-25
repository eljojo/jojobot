//! **A write that moved behind the log port is found by search afterwards, as a write
//! through the port always was.** The production stack is `Mentioning(SharedFold(Folded(
//! Observed(DoltMemory))))` with the search index beside it as a subscriber of what the
//! writer publishes. A write through `Writes` over the log path no longer passes the fold,
//! so it publishes nothing and the index never re-reads the thing it touched. This drives
//! the stack the binary builds, with the handle the binary will build over the writer's
//! log, and asks search for what each handle wrote.
//!
//! **A test binary of its own, because `open_provisioned` seeds a process-wide kind set
//! and refuses a second call.**

use std::sync::Arc;

use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::owners::MemoryOwners;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::memory::search::{Hit, SearchQuery};
use jojobot_domain::memory::{EntityId, NewEntity};

/// The handles of the things a text search finds.
async fn found(
    search: &Arc<dyn jojobot_domain::memory::search::Search>,
    text: &str,
) -> Vec<String> {
    search
        .search(&SearchQuery::text(text))
        .await
        .expect("search answers")
        .into_iter()
        .filter_map(|hit| match hit {
            Hit::Entity { entity, .. } => Some(entity.id.to_string()),
            _ => None,
        })
        .collect()
}

/// IGNORED until the post-append hook lands (dev10, the layers a moved verb no longer
/// passes): watched RED on `em-935-step6-r4`'s stack with the index filled first, the
/// control found and the log-path write not. The line that builds the hook takes the
/// attribute off.
#[tokio::test]
#[ignore = "red until a moved verb publishes its change to the search index"]
async fn a_write_through_the_log_path_handle_is_found_by_search_as_a_write_through_the_port_is() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-log-path-search");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let _scratch = Scratch(path.clone());
    let mut server = Dolt::start(&path, free_port())
        .await
        .expect("the store comes up");
    migrate::run(server.pool()).await.expect("the schema");

    let supplied = jojobot_mcp::provisions();
    let bare = DoltMemory::open(server.pool().clone()).knowing(supplied.clone());
    let counted = bare.clone();
    let resolved = jojobot::wiring::open_provisioned(bare, supplied.clone())
        .await
        .expect("the build's provisions do not collide with an empty store");
    jojobot_adapters::testing::legacy::import_claims_supplying(server.pool(), &supplied).await;
    counted.start_journaling();
    let (folded, indexed) = jojobot::wiring::assemble_memory(resolved.clone())
        .await
        .expect("the index opens");
    jojobot_adapters::testing::open_seam(&folded.writer(), server.pool()).await;
    folded
        .rebuild()
        .await
        .expect("the fold fills from the State");
    let owners = Arc::new(MemoryOwners::new(indexed.memory()));
    let mail = Arc::new(DoltMailboxes::open(server.pool().clone(), owners));
    let stamp = jojobot_domain::session::history::WriteStamp::new();
    let sessions = Arc::new(DoltSessions::open(server.pool().clone()).stamped_by(stamp.clone()));
    let wired =
        jojobot::wiring::assemble_ports(indexed.clone(), mail, sessions, stamp, Clock::Real);

    // **The index is filled before anything is written, as the boot fills it.** An index
    // that was never filled answers a search with a full fill of its own, which would
    // find both things whatever was or was not published, and the case would say nothing.
    indexed.rebuild().await.expect("the index fills");

    // The control: a thing made through the port the binary serves today.
    (**indexed)
        .add_entity(NewEntity::new(
            EntityId("thing:alpha".into()),
            "Alpha",
            "assembled-stack-case",
        ))
        .await
        .expect("the thing is created")
        .written()
        .expect("nothing collides");

    // The subject: a thing made through the handle over the writer's log, with the
    // runner the log path requires.
    let writer = folded.writer();
    let writes = Writes::over_log(writer.write_port(), Clock::Real).serialised_by(writer.serial());
    writes
        .add_entity(NewEntity::new(
            EntityId("thing:sigma".into()),
            "Sigma",
            "assembled-stack-case",
        ))
        .await
        .expect("the thing is created")
        .written()
        .expect("nothing collides");

    assert!(
        found(&wired.search, "Alpha")
            .await
            .contains(&"thing:alpha".to_string()),
        "search finds what the port wrote"
    );
    assert!(
        found(&wired.search, "Sigma")
            .await
            .contains(&"thing:sigma".to_string()),
        "search finds what the handle over the log wrote"
    );
    server.stop().await;
}
