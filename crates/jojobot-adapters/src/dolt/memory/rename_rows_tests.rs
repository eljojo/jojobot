//! **A rename decided over the claims State writes only its own rows**, however
//! many records name the handle. The tables are counted before and after, on a
//! real store.

use jiff::civil::date;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::ClaimSize;
use jojobot_domain::log::claims::job::{CaptureJob, within};
use jojobot_domain::memory::{EntityId, Guarded, Memory, NewEntity, NewFact, Override};
use std::sync::Arc;

use super::DoltMemory;
use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, imported_database};
use crate::writer::Writer;

const TABLES: [&str; 7] = [
    "entity",
    "entity_write",
    "entity_former_handle",
    "fact",
    "fact_write",
    "field_write",
    "field_link",
];

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

async fn counts(store: &sqlx::MySqlPool) -> Vec<i64> {
    let mut counted = Vec::new();
    for table in TABLES {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        counted.push(
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(store)
                .await
                .unwrap_or_else(|error| panic!("{table}: {error}")),
        );
    }
    counted
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rename_writes_its_own_rows_however_many_records_name_the_handle() {
    jojobot_domain::memory::kinds::load_shipped();
    let scratch = Scratch::new("rename-rows");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = imported_database(&server, "alpha").await.unwrap();
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(store.clone()))
        .await
        .expect("the kinds are seeded");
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
    for n in 0..50 {
        let mut fact = NewFact::about(
            id("person:marge"),
            format!("names homer {n}"),
            date(2026, 4, 20),
        );
        fact.fields = [(format!("friend{n}"), "person:homer".to_string())].into();
        fact.sets = [format!("friend{n}")].into();
        let memory = memory.clone();
        let work = writer.run(async move { memory.capture(fact).await });
        match within(job(), work).await.expect("capture") {
            Guarded::Written(_) => {}
            blocked => panic!("the capture was blocked: {blocked:?}"),
        }
    }
    let seam = writer.seam().expect("setup opened the claims State");
    let original = seam
        .read_claims(|state| state.resolve("person:homer").cloned())
        .expect("the State holds the thing before the rename");
    let before = counts(&store).await;
    let renamed = {
        let memory = memory.clone();
        writer
            .run(async move {
                memory
                    .rename_entity(
                        &id("person:homer"),
                        &id("person:bart"),
                        None,
                        date(2026, 4, 22),
                        Override::none(),
                        None,
                    )
                    .await
            })
            .await
            .expect("the rename is admitted")
            .written()
            .expect("not blocked")
    };
    assert_eq!(renamed.id, id("person:bart"));
    seam.read_claims(|state| {
        assert_eq!(state.resolve("person:bart"), Some(&original));
        assert_eq!(state.resolve("person:homer"), None);
        assert_eq!(
            state.canonical_handle("person:homer"),
            Some(id("person:bart"))
        );
    });
    let after = counts(&store).await;
    let grew: Vec<(&str, i64)> = TABLES
        .iter()
        .zip(before.iter().zip(&after))
        .map(|(table, (before, after))| (*table, after - before))
        .filter(|(_, grew)| *grew != 0)
        .collect();
    assert_eq!(
        grew,
        [("entity_write", 1), ("entity_former_handle", 1)],
        "a rename adds one version of the thing and one former handle, and no other row"
    );
    let served = memory
        .fields(&id("person:marge"))
        .await
        .expect("the fields read");
    assert!(
        served.values().all(|value| value == "person:bart"),
        "every record serves the new handle: {served:?}"
    );
    server.stop().await;
}
