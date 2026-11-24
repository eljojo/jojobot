//! **A rename decided over the claims State writes only its own rows**, however
//! many records name the handle. The tables are counted before and after, on a
//! real store. The SQL count stays the same with zero and 1,000 references.

use jiff::civil::date;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::ClaimSize;
use jojobot_domain::log::claims::job::{CaptureJob, within};
use jojobot_domain::memory::{Entity, EntityId, Guarded, Memory, NewEntity, NewFact, Override};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing_subscriber::layer::{Context, SubscriberExt};

use super::DoltMemory;
use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

struct CountStatements(Arc<AtomicUsize>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CountStatements {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

async fn rename(memory: &DoltMemory, writer: &Writer, from: &str, to: &str) -> Entity {
    let (memory, from, to) = (memory.clone(), id(from), id(to));
    writer
        .run(async move {
            memory
                .rename_entity(&from, &to, None, date(2026, 4, 22), Override::none(), None)
                .await
        })
        .await
        .expect("the rename is admitted")
        .written()
        .expect("not blocked")
}

// The writer and caller share this thread's SQL tracing dispatcher.
#[tokio::test]
async fn a_rename_writes_its_own_rows_however_many_records_name_the_handle() {
    let statements = Arc::new(AtomicUsize::new(0));
    let _counting = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(CountStatements(statements.clone())),
    );
    jojobot_domain::memory::kinds::load_shipped();
    let scratch = Scratch::new("rename-rows");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&store).await;
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(store.clone()))
        .await
        .expect("the kinds are seeded");
    crate::testing::declare_shipped_kinds_in_the_log(&store).await;
    let memory = DoltMemory::open(store.clone())
        .on_clock(Clock::stating(date(2026, 4, 22)))
        .journaled();
    let writer = Writer::default();
    for (handle, name) in [("person:homer", "Homer"), ("person:marge", "Marge")] {
        let (memory, new) = (memory.clone(), NewEntity::new(id(handle), name, "fixture"));
        writer
            .run(async move { memory.add_entity(new).await })
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    let seam = writer.seam().expect("setup opened the claims State");
    let original = seam
        .read_claims(|state| state.resolve("person:homer").cloned())
        .expect("the State holds the thing before the rename");
    let start = statements.load(Ordering::SeqCst);
    assert_eq!(
        rename(&memory, &writer, "person:homer", "person:bart")
            .await
            .id,
        id("person:bart")
    );
    let without_references = statements.load(Ordering::SeqCst) - start;
    assert!(
        without_references > 0,
        "the SQL instrument saw no rename statement"
    );
    let job = || {
        CaptureJob::new(
            &Actor::Operator,
            None,
            Arc::new(|_, _| {
                Some(ClaimSize {
                    size: 1,
                    room: 100_000,
                    row: None,
                })
            }),
            None,
        )
    };
    for n in 0..1000 {
        let mut fact = NewFact::about(
            id("person:marge"),
            format!("names bart {n}"),
            date(2026, 4, 20),
        );
        fact.fields = [(format!("friend{n}"), "person:bart".to_string())].into();
        fact.sets = [format!("friend{n}")].into();
        let memory = memory.clone();
        let work = writer.run(async move { memory.capture(fact).await });
        match within(job(), work).await.expect("capture") {
            Guarded::Written(_) => {}
            blocked => panic!("the capture was blocked: {blocked:?}"),
        }
    }
    let start = statements.load(Ordering::SeqCst);
    let renamed = rename(&memory, &writer, "person:bart", "person:lisa").await;
    let with_references = statements.load(Ordering::SeqCst) - start;
    assert_eq!(
        with_references, without_references,
        "the SQL count grew with 1,000 referencing records"
    );
    assert_eq!(renamed.id, id("person:lisa"));
    seam.read_claims(|state| {
        assert_eq!(state.resolve("person:lisa"), Some(&original));
        assert_eq!(state.resolve("person:bart"), None);
        assert_eq!(state.resolve("person:homer"), None);
        assert_eq!(
            state.canonical_handle("person:homer"),
            Some(id("person:lisa"))
        );
    });
    server.stop().await;
}
