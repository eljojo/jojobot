//! **Two captures racing for a thread's last slot go through the owned writer,
//! over the real store, and exactly one lands.**
//!
//! The bare-store race in `dolt_store.rs` proves the store's commit conflict.
//! Production never reaches that conflict: every write passes through the
//! writer, which runs one write at a time. This case sends the race through
//! that mechanism, so it goes red when the writer stops serialising.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::{EntityId, FactStatus, MemoryError, NewEntity, NewFact};
use tokio::sync::Barrier;
use tokio::time::timeout;

/// **A store that holds each capture at its door until a second one arrives**,
/// and records how many were inside together. The two captures meet at a
/// barrier, so a writer that lets them in together is forced to overlap them,
/// not left to the scheduler. A writer that keeps them apart leaves the first
/// capture alone at the barrier, which gives up after a bound and goes on; the
/// bound costs time only when the writer works. The count is the evidence that
/// the race was run and not merely started.
struct Rendezvous {
    inner: Arc<dyn jojobot_domain::log::claims::WritePort>,
    armed: AtomicBool,
    meet: Barrier,
    inside: AtomicUsize,
    peak: AtomicUsize,
}

/// How long a capture waits for a second one when the writer keeps them apart.
const WAIT_FOR_THE_OTHER: Duration = Duration::from_secs(2);

impl jojobot_domain::log::claims::ClaimsLender for Rendezvous {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(self.inner.as_ref(), read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for Rendezvous {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::claims::WritePort for Rendezvous {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.inside.fetch_add(1, Ordering::SeqCst);
        if self.armed.load(Ordering::SeqCst) {
            let _ = timeout(WAIT_FOR_THE_OTHER, self.meet.wait()).await;
        }
        self.peak
            .fetch_max(self.inside.load(Ordering::SeqCst), Ordering::SeqCst);
        let answer = self.inner.settle().await;
        self.inside.fetch_sub(1, Ordering::SeqCst);
        answer
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        self.inner.submit(receipt, ledger, claims, at).await
    }

    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.inner.app_attempt(key)
    }
}

/// **The loser is told the thread is full, never to retry.** A retry answer
/// (`Conflict`) means both captures read the count together and the store
/// settled the race at commit, which is the path the writer exists to close.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_captures_racing_for_the_last_slot_through_the_writer_land_one_and_refuse_one() {
    timeout(Duration::from_secs(180), the_race())
        .await
        .expect("the case finished: a hang is a failure, not a wait");
}

async fn the_race() {
    let scratch = Scratch::new("record-capacity-writer-race");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "record_capacity_writer_race")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_adapters::testing::TestStore::open(&pool).await;

    let served = jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .into_folded();
    let writer = served.writer();
    let door = Arc::new(Rendezvous {
        inner: writer.write_port(),
        armed: AtomicBool::new(false),
        meet: Barrier::new(2),
        inside: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
    });
    jojobot_adapters::testing::open_seam(&writer, &pool).await;
    served.rebuild().await.expect("the image fills");

    let writes = jojobot_domain::log::claims::Writes::over_log(
        door.clone(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    let reads = served.reads();
    let thread = EntityId("thread:record-capacity-race".into());
    writes
        .add_entity(NewEntity::new(thread.clone(), "Race", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("nothing collides");
    writes
        .capture(NewFact {
            sets: ["record_capacity".to_string()].into_iter().collect(),
            fields: [("record_capacity".to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(thread.clone(), "the thread holds two", date(2026, 10, 1))
        })
        .await
        .expect("the first record lands");

    door.armed.store(true, Ordering::SeqCst);
    let before = writer.submitted_jobs();
    let a = writes.capture(NewFact::about(thread.clone(), "racer A", date(2026, 10, 2)));
    let b = writes.capture(NewFact::about(thread.clone(), "racer B", date(2026, 10, 2)));
    let (ra, rb) = tokio::join!(a, b);

    assert_eq!(
        writer.submitted_jobs() - before,
        2,
        "both captures were accepted by the writer's queue"
    );
    assert_eq!(
        door.peak.load(Ordering::SeqCst),
        1,
        "the writer let one capture in at a time"
    );
    let landed = [&ra, &rb].iter().filter(|r| r.is_ok()).count();
    assert_eq!(
        landed, 1,
        "exactly one racer takes the last slot: {ra:?} / {rb:?}"
    );
    let loser = [ra, rb]
        .into_iter()
        .find_map(Result::err)
        .expect("one racer lost");
    assert!(
        matches!(loser, MemoryError::OverCapacity { .. }),
        "the loser is told the thread is full, not to retry: {loser:?}"
    );
    // Read from the claims State, which the writes decided, and not from the rows.
    let live = reads
        .recall(&thread)
        .await
        .expect("recall ok")
        .into_iter()
        .filter(|f| f.status == FactStatus::Active)
        .count();
    assert_eq!(live, 2, "the thread never holds a third record");

    store.stop().await;
}
