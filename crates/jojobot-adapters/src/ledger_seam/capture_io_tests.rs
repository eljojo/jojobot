//! A capture decides over the booted State and only appends to the real log.

use jojobot_domain::testing::SaysNo;
use jojobot_domain::testing::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use async_trait::async_trait;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::{ClaimEvent, State};
use jojobot_domain::log::{
    Append, BatchId, LogError, LogStore, Position, SealedBatch, ValidatedSnapshot, Validity,
};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};

use super::Seam;
use super::fixtures::{at, event};
use crate::dolt::{Dolt, migrate};
use crate::dolt_log::DoltLog;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

struct AppendOnly {
    inner: DoltLog,
    armed: AtomicBool,
    appends: AtomicUsize,
    other: AtomicUsize,
}

impl AppendOnly {
    fn other_call(&self) -> Result<(), LogError> {
        if self.armed.load(Ordering::SeqCst) {
            self.other.fetch_add(1, Ordering::SeqCst);
            Err(LogError::Store(
                "a capture called the log outside append".into(),
            ))
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl LogStore for AppendOnly {
    async fn validity(&self) -> Result<Validity, LogError> {
        self.other_call()?;
        self.inner.validity().await
    }

    async fn append(&self, head: Position, batch: &SealedBatch) -> Result<Append, LogError> {
        if self.armed.load(Ordering::SeqCst) {
            self.appends.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.append(head, batch).await
    }

    async fn read_from(&self, from: Position, bound: usize) -> Result<Vec<SealedBatch>, LogError> {
        self.other_call()?;
        self.inner.read_from(from, bound).await
    }

    async fn load_snapshot(&self) -> Result<Option<ValidatedSnapshot>, LogError> {
        self.other_call()?;
        self.inner.load_snapshot().await
    }

    async fn store_snapshot(&self, snapshot: &ValidatedSnapshot) -> Result<(), LogError> {
        self.other_call()?;
        self.inner.store_snapshot(snapshot).await
    }
}

fn setting(home: &EntityId, key: &str, value: &str) -> NewFact {
    let mut fact = build_new_fact(home.clone(), key, jiff::civil::date(2026, 11, 1));
    fact.fields.insert(key.into(), value.into());
    fact.sets.insert(key.into());
    fact
}

#[tokio::test]
async fn a_capture_after_boot_calls_only_the_real_logs_append() {
    let scratch = Scratch::new("capture-append-only");
    let mut server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let pool = migrated_database(&server, "alpha").await.unwrap();
    migrate::run(&pool).await.unwrap();
    let writer = Writer::default();
    let log = Arc::new(AppendOnly {
        inner: DoltLog::open(pool, writer.clone()).await.unwrap(),
        armed: AtomicBool::new(false),
        appends: AtomicUsize::new(0),
        other: AtomicUsize::new(0),
    });
    // The same kind reconciliation and completed-import prefix as the booted log fixture.
    let mut members: Vec<_> = jojobot_domain::log::claims::import::reconcile_kinds(
        &State::default(),
        &jojobot_domain::memory::kinds::SHIPPED,
        &[],
    )
    .iter()
    .map(crate::claims_log::codec::encode)
    .collect();
    members.push(crate::claims_log::codec::encode(&event(
        ClaimEvent::ImportCompleted { events: 0 },
    )));
    let import = SealedBatch::seal(
        BatchId("claims-import:0:0".into()),
        Position(0),
        at(0),
        crate::ledger_log::REPRESENTATION_VERSION,
        members,
    )
    .unwrap();
    log.append(Position(0), &import).await.unwrap();
    let seam = Seam::over(log.clone()).await.unwrap();
    let reads = super::logstore_tests::reads_of(&seam);
    // The log's own writer already holds a seam over the log without the counts, so the verbs
    // run through a writer over this one.
    let writes = Writer::holding(seam.clone()).writes(Clock::Real);
    let plain = EntityId("person:homer".into());
    let collection = EntityId("topic:alpha".into());
    let member = EntityId("decision:beta".into());
    let capped = EntityId("thread:gamma".into());
    for (id, name) in [
        (&plain, "Homer"),
        (&collection, "Alpha"),
        (&capped, "Gamma"),
    ] {
        writes
            .add_entity(NewEntity::new(id.clone(), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    writes
        .capture(setting(&collection, "numbers_by", "slot"))
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .add_entity(NewEntity {
            parent: Some(collection.clone()),
            ..NewEntity::new(member.clone(), "Beta", "fixture")
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .capture(setting(&member, "slot", "1"))
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .capture(setting(&capped, "record_capacity", "2"))
        .await
        .unwrap()
        .written()
        .unwrap();

    log.armed.store(true, Ordering::SeqCst);
    for (index, home) in [&plain, &plain, &member, &capped].into_iter().enumerate() {
        let body = format!("alpha {index}");
        writes
            .capture(build_new_fact(
                home.clone(),
                &body,
                jiff::civil::date(2026, 11, 2),
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        assert_eq!(log.appends.load(Ordering::SeqCst), index + 1);
        assert_eq!(log.other.load(Ordering::SeqCst), 0);
        assert!(
            reads
                .recall(home)
                .unwrap()
                .iter()
                .any(|fact| fact.content == body)
        );
    }
    assert!(
        (writes
            .capture(build_new_fact(
                capped,
                "beta",
                jiff::civil::date(2026, 11, 2)
            ))
            .await)
            .says_no("OverCapacity", &[])
    );
    assert_eq!(log.appends.load(Ordering::SeqCst), 4);
    assert_eq!(log.other.load(Ordering::SeqCst), 0);
    assert!(
        log.read_from(Position(0), 1).await.is_err(),
        "the armed boundary refuses a read"
    );
    assert_eq!(log.other.load(Ordering::SeqCst), 1);
    drop(writes);
    drop(reads);
    drop(seam);
    drop(log);
    writer.drain().await;
    drop(writer);
    server.stop().await;
}
