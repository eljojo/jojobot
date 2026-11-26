//! **A fresh log is what the import of an empty database leaves, and a store opened
//! over it answers from the claims State.**
//!
//! The boot imports the rows of a store before it serves. A store that holds no row
//! has nothing to import, and the log it begins with is the one the import of an
//! empty database writes. These cases hold the two to the same events, hold the
//! second call to nothing, and serve a write made through the store.

use jojobot_adapters::fold::Folded;
use std::sync::Arc;

use std::collections::BTreeMap;

use jojobot_adapters::claims_import::{
    ClaimsImportError, Imported, begin_a_fresh_log, begin_a_fresh_log_of_an_empty_store,
    import_claims_once,
};
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{TestStore, claims_events, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{Entity, EntityId, EntityKind, NewEntity};

#[derive(Clone)]
struct Store {
    folded: Arc<Folded>,
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<Folded>>) -> Store {
        Store::at(folded, jojobot_domain::clock::Clock::Real)
    }

    fn at(folded: impl Into<Arc<Folded>>, clock: jojobot_domain::clock::Clock) -> Store {
        let folded: Arc<Folded> = folded.into();
        let writer = folded.writer();
        Store {
            writes: jojobot_domain::log::claims::Writes::over_log(writer.write_port(), clock)
                .serialised_by(writer.serial()),
            reads: folded.reads(),
            folded,
        }
    }

    fn writer(&self) -> jojobot_adapters::writer::Writer {
        self.folded.writer()
    }
}

fn the_build_supplies_a_view() -> Provisions {
    Provisions::new(vec![Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: EntityId("view:loops".to_string()),
            kind: EntityKind::VIEW,
            name: "The loops view".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        BTreeMap::new(),
    )])
}

fn at() -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_700_000_000).expect("a moment")
}

async fn empty_database(label: &str) -> sqlx::MySqlPool {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    pool
}

/// **The same events, for a build that supplies nothing and for one that supplies a
/// record.** The import reads every table and finds none of its rows; the fresh log
/// reads no table. Both end in the event that says the import ran to its end.
#[tokio::test]
async fn a_fresh_log_holds_the_events_the_import_of_an_empty_database_holds() {
    for (label, supplied) in [
        ("fresh_log_none", Provisions::default()),
        ("fresh_log_view", the_build_supplies_a_view()),
    ] {
        let imported = empty_database(&format!("{label}_imported")).await;
        let fresh = empty_database(&format!("{label}_fresh")).await;
        {
            let writer = Writer::default();
            let done = import_claims_once(&writer, &imported, &supplied, at())
                .await
                .expect("the import runs");
            assert!(matches!(done, Imported::Done { .. }), "{done:?}");
            writer.drain().await;
        }
        {
            let writer = Writer::default();
            let done = begin_a_fresh_log(&writer, &fresh, &supplied, at())
                .await
                .expect("the log begins");
            assert!(matches!(done, Imported::Done { .. }), "{done:?}");
            writer.drain().await;
        }
        let (from_the_import, from_the_fresh_log) =
            (claims_events(&imported).await, claims_events(&fresh).await);
        assert!(
            !from_the_fresh_log.is_empty(),
            "{label}: a fresh log holds the event that ends an import"
        );
        assert_eq!(from_the_fresh_log, from_the_import, "{label}");
    }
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

/// **The helper that imports before a case opens a writer begins a fresh log when
/// the database holds no row, and refuses a database that holds one; the legacy
/// helper imports the rows.** The first leaves the events a fresh log holds, and
/// the legacy helper leaves a baseline of the row the case seeded.
#[tokio::test]
async fn the_import_helper_begins_a_fresh_log_only_where_there_is_nothing_to_import() {
    use jojobot_domain::log::claims::ClaimEvent;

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

    let seeded = empty_database("fresh_log_helper_rows").await;
    jojobot_adapters::testing::booted(&seeded).await;
    jojobot_adapters::testing::legacy::seed_entity_rows(
        &seeded,
        NewEntity::new(EntityId("person:homer".into()), "Homer", "user-named"),
    )
    .await
    .expect("the row is seeded");
    jojobot_adapters::testing::legacy::import_claims_now(&seeded).await;
    assert!(
        claims_events(&seeded).await.iter().any(|event| matches!(
            &event.payload,
            ClaimEvent::ObjectBaselined { body, .. } if body.name == "Homer"
        )),
        "a database that holds a row is imported"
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
