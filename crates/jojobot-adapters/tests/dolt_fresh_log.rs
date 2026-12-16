//! A fresh store begins its claims log before serving writes from the State.

use jojobot_adapters::served_state::ServedState;
use std::sync::Arc;

use jojobot_adapters::claims_import::{
    ClaimsImportError, Imported, begin_a_fresh_log, begin_a_fresh_log_of_an_empty_store,
};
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

/// **A log that already holds a claims event is left as it is.** Beginning it a
/// second time answers that it was done and appends nothing.
#[tokio::test]
async fn beginning_a_log_that_has_begun_appends_nothing() {
    let pool = empty_database("fresh_log_twice").await;
    let writer = Writer::default();
    let first = begin_a_fresh_log(&writer, &pool, &Provisions::default(), at())
        .await
        .expect("the log begins");
    assert!(matches!(first, Imported::Done { .. }), "{first:?}");
    let held = claims_events(&pool).await.len();
    let second = begin_a_fresh_log(&writer, &pool, &Provisions::default(), at())
        .await
        .expect("the second call answers");
    assert_eq!(second, Imported::AlreadyDone);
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
    let listed = world
        .reads
        .list_entities(None)
        .await
        .expect("the State answers");
    assert!(
        listed.iter().any(|entity| entity.id == homer),
        "the State lists what was written: {listed:?}"
    );
}

/// The test store begins an empty database with the fresh log's events.
#[tokio::test]
async fn the_import_helper_begins_a_fresh_log_only_where_there_is_nothing_to_import() {
    let empty = empty_database("fresh_log_helper_empty").await;
    jojobot_adapters::testing::TestStore::open(&empty).await;
    let begun = empty_database("fresh_log_helper_begun").await;
    {
        let writer = Writer::default();
        begin_a_fresh_log(&writer, &begun, &Provisions::default(), at())
            .await
            .expect("the log begins");
        writer.drain().await;
    }
    // The helper then settles the shipped declarations, as the boot does, so the
    // events it leaves begin with the fresh log's own.
    let (helped, fresh) = (claims_events(&empty).await, claims_events(&begun).await);
    assert_eq!(
        &helped[..fresh.len()],
        &fresh[..],
        "an empty database begins with a fresh log"
    );
}

/// **A fresh log refuses a database that holds a row to import**, through the
/// function that begins it and through every store a case opens over it. A log
/// begun over a planted row would omit the row without a word.
#[tokio::test]
async fn a_fresh_log_refuses_a_database_that_holds_a_row() {
    let pool = empty_database("fresh_log_refuses_rows").await;
    jojobot_adapters::testing::booted(&pool).await;
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(EntityId("person:homer".into()), "Homer", "user-named"),
    )
    .await
    .expect("the row is seeded");

    let writer = Writer::default();
    let begun =
        begin_a_fresh_log_of_an_empty_store(&writer, &pool, &Provisions::default(), at()).await;
    assert!(
        matches!(&begun, Err(ClaimsImportError::Unmappable(why)) if why.contains("omit")),
        "the refusal is the Unmappable error that names the omitted rows: {begun:?}"
    );

    let opened = {
        let pool = pool.clone();
        tokio::spawn(async move { TestStore::open(&pool).await.reads }).await
    };
    let Err(refused) = opened else {
        panic!("a store opened over a planted row must refuse");
    };
    let payload = refused.into_panic();
    let said = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|text| text.to_string()))
        .expect("the refusal panics with a message");
    assert!(
        said.contains("Unmappable") && said.contains("omit"),
        "the store refuses with the same Unmappable error: {said}"
    );
}
