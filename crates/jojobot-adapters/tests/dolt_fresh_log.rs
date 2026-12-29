//! A fresh store begins its claims log before serving writes from the State.

use jojobot_adapters::served_state::ServedState;
use std::sync::Arc;

use jojobot_adapters::claims_import::{Imported, begin_a_fresh_log};
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{TestStore, claims_events, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::{EntityId, NewEntity};

#[derive(Clone)]
struct Store {
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<ServedState>>) -> Store {
        Store::at(folded, jojobot_domain::clock::Clock::Real)
    }

    fn at(folded: impl Into<Arc<ServedState>>, clock: jojobot_domain::clock::Clock) -> Store {
        let folded: Arc<ServedState> = folded.into();
        let writer = folded.writer();
        Store {
            writes: jojobot_domain::log::claims::Writes::over_log(writer.family_port(), clock)
                .serialised_by(writer.serial()),
            reads: folded.reads(),
        }
    }
}

fn at() -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_700_000_000).expect("a moment")
}

async fn empty_database(label: &str) -> sqlx::MySqlPool {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    pool
}

/// **A store whose log holds a batch is left as it is.** Beginning it a second time
/// answers that the store is not empty and appends nothing.
#[tokio::test]
async fn beginning_a_log_that_has_begun_appends_nothing() {
    let pool = empty_database("fresh_log_twice").await;
    let writer = Writer::default();
    let first = begin_a_fresh_log(
        &writer,
        &pool,
        &jojobot_domain::log::claims::supply::Build::of(Provisions::default()),
        at(),
    )
    .await
    .expect("the log begins");
    assert!(matches!(first, Imported::Done { .. }), "{first:?}");
    let held = claims_events(&pool).await.len();
    let second = begin_a_fresh_log(
        &writer,
        &pool,
        &jojobot_domain::log::claims::supply::Build::of(Provisions::default()),
        at(),
    )
    .await
    .expect("the second call answers");
    assert_eq!(second, Imported::NotEmpty);
    assert_eq!(
        claims_events(&pool).await.len(),
        held,
        "nothing was appended"
    );
    writer.drain().await;
}

/// **A store opened over a fresh log answers a write made through it, from the
/// claims State.** The write is an event, the reads serve it, and no row was
/// imported to make it so.
#[tokio::test]
async fn a_store_over_a_fresh_log_serves_what_is_written_through_it() {
    let pool = empty_database("fresh_log_store").await;
    // The kinds the process parses a handle against are loaded, as a booted store's are.
    jojobot_adapters::testing::booted(&pool).await;
    let world = Store::of(TestStore::open(&pool).await.into_folded());
    let homer = EntityId("person:homer".into());
    world
        .writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "user-named"))
        .await
        .expect("the write answers")
        .written()
        .expect("nothing blocks it");
    let listed = world.reads.list_entities(None).expect("the State answers");
    assert!(
        listed.iter().any(|entity| entity.id == homer),
        "the State lists what was written: {listed:?}"
    );
}
