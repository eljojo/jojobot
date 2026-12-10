//! **Every write verb of the log path, dropped after the real store committed, leaves what
//! is served equal to what the log holds.**
//!
//! A caller that stops waiting drops its future once the batch is on the log and before the
//! served State has followed. The work after the commit belongs to the writer, so the State
//! must catch up all the same. Each row holds the commit, drops the caller, lets the commit
//! go, drains the writer and then asks two questions of the real store: the log gained the
//! batch, and a State replayed from the persisted events serves what the live one serves.
//! The row also checks that the write changed what is served, so a call that wrote nothing
//! cannot pass for one that was dropped.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use jiff::civil::date;
use jojobot_adapters::follower::Follower;
use jojobot_adapters::testing::{TestStore, booted, claims_events, shared_database};
use jojobot_adapters::writer::publish::{Change, Subscriber};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, Reads, State, WritePort, Writes};
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    EntityId, EntityPatch, FactPatch, MemoryError, NewEntity, NewFact, Override,
};

/// A port that holds every commit after it landed, until the case lets it go.
struct HoldsAfterTheCommit {
    inner: Arc<dyn WritePort>,
    landed: Arc<AtomicUsize>,
    held: Arc<tokio::sync::Semaphore>,
}

impl ClaimsLender for HoldsAfterTheCommit {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(self.inner.as_ref(), read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for HoldsAfterTheCommit {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl WritePort for HoldsAfterTheCommit {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.inner.settle().await
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<Event<ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        self.inner.submit(receipt, ledger, claims, at).await?;
        self.landed.fetch_add(1, Ordering::SeqCst);
        self.held
            .acquire()
            .await
            .expect("the hold is never closed")
            .forget();
        Ok(())
    }
    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.inner.app_attempt(key)
    }
}

/// What the writer's subscribers were told, in order.
#[derive(Default)]
struct Told(Mutex<Vec<Change>>);

#[async_trait::async_trait]
impl Subscriber for Told {
    async fn changed(&self, changes: &[Change]) {
        self.0.lock().expect("told").extend_from_slice(changes);
    }
}

impl Told {
    fn things(&self) -> usize {
        self.0
            .lock()
            .expect("told")
            .iter()
            .filter(|change| matches!(change, Change::Things { .. }))
            .count()
    }
}

struct World {
    pool: sqlx::MySqlPool,
    told: Arc<Told>,
    store: TestStore,
    /// The verbs whose commit is held and whose caller the case drops.
    hanging: Writes,
    landed: Arc<AtomicUsize>,
    held: Arc<tokio::sync::Semaphore>,
}

impl World {
    async fn open(label: &str) -> World {
        let pool = shared_database(label).await.expect("a database of its own");
        jojobot_adapters::dolt::migrate::run(&pool)
            .await
            .expect("the schema");
        booted(&pool).await;
        let store = TestStore::open(&pool).await;
        let landed = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let writer = store.writer();
        let told = Arc::new(Told::default());
        writer.subscribe_borrowed(Arc::downgrade(&told) as _);
        let hanging = Writes::over_log(
            Arc::new(HoldsAfterTheCommit {
                inner: writer.write_port(),
                landed: landed.clone(),
                held: held.clone(),
            }),
            Clock::Real,
        )
        .serialised_by(writer.serial())
        .with_after_append(Arc::new(Follower::over(writer)));
        World {
            pool,
            told,
            store,
            hanging,
            landed,
            held,
        }
    }

    /// A setup write that is not under test: it is followed to its end.
    async fn add(&self, handle: &str, name: &str, parent: Option<&str>) {
        self.store
            .writes
            .add_entity(NewEntity {
                parent: parent.map(|p| EntityId(p.into())),
                ..NewEntity::new(EntityId(handle.into()), name, "fold-dropped")
            })
            .await
            .expect("add_entity")
            .written()
            .expect("not blocked");
    }

    async fn say(&self, handle: &str, content: &str) -> jojobot_domain::memory::Fact {
        self.store
            .writes
            .capture(NewFact::about(
                EntityId(handle.into()),
                content,
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("not blocked")
    }

    /// **One verb, dropped after the store committed it.**
    async fn dropped<Fut>(&self, verb: &str, call: impl FnOnce(Writes) -> Fut)
    where
        Fut: Future + Send + 'static,
        Fut::Output: Send + 'static,
    {
        let events_before = claims_events(&self.pool).await.len();
        let served_before = served(&self.store.reads).await;
        let landed_before = self.landed.load(Ordering::SeqCst);
        let told_before = self.told.things();
        let running = tokio::spawn(call(self.hanging.clone()));
        let mut waited = 0;
        while self.landed.load(Ordering::SeqCst) == landed_before {
            assert!(waited < 3000, "{verb}: the commit never landed");
            waited += 1;
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        running.abort();
        let _ = running.await;
        self.held.add_permits(1);
        self.store.writer().drain().await;

        let events = claims_events(&self.pool).await;
        assert!(
            events.len() > events_before,
            "{verb}: the batch is on the log"
        );
        let replayed = Reads::new(
            Arc::new(Mutex::new(State::replay(events.iter()))),
            Arc::new(|| Ok(())),
        );
        let live = served(&self.store.reads).await;
        assert_eq!(
            live,
            served(&replayed).await,
            "{verb}: what is served equals what the log replays to"
        );
        assert_ne!(
            live, served_before,
            "{verb}: the write changed what is served"
        );
        assert_eq!(
            self.told.things(),
            told_before + 1,
            "{verb}: the subscribers were told once, though the caller was gone"
        );
    }
}

/// Everything the claims State answers that a write can change.
async fn served(reads: &Reads) -> String {
    format!(
        "{:?}|{:?}|{:?}",
        reads.scan().await,
        reads.list_entities(None).await,
        reads.declared_types().await,
    )
}

/// **Each write verb of the log path, dropped after the store committed.**
#[tokio::test]
async fn a_log_write_dropped_after_the_real_store_committed_leaves_what_is_served_correct() {
    let world = World::open("folddroppedlog").await;
    let id = |handle: &str| EntityId(handle.into());
    let caller = id("bot:sigma");

    world.add("thing:delta", "Delta Station", None).await;
    world.add("person:homer", "Homer", None).await;
    world.add("person:bart", "Bart", None).await;
    world
        .add("work:gamma", "Gamma job", Some("thing:delta"))
        .await;

    world
        .dropped("add_entity", |w| async move {
            w.add_entity(NewEntity::new(
                EntityId("place:springfield".into()),
                "Springfield",
                "fold-dropped",
            ))
            .await
        })
        .await;
    world
        .dropped("add_entity_with_first_claim", |w| async move {
            w.add_entity_with_first_claim(
                NewEntity::new(EntityId("work:zeta".into()), "Zeta job", "fold-dropped"),
                NewFact::about(
                    EntityId("work:zeta".into()),
                    "zeta, born with a claim",
                    date(2026, 9, 2),
                ),
            )
            .await
        })
        .await;
    world
        .dropped("capture", |w| async move {
            w.capture(NewFact::about(
                EntityId("person:homer".into()),
                "homer likes donuts",
                date(2026, 9, 2),
            ))
            .await
        })
        .await;

    let held = world.say("work:gamma", "gamma is under way").await;
    let by = caller.clone();
    world
        .dropped("update_fact", move |w| async move {
            w.update_fact(
                &held.address(),
                FactPatch {
                    content: Some("gamma is nearly done".into()),
                    ..Default::default()
                },
                &by,
            )
            .await
        })
        .await;

    let doomed = world.say("person:bart", "bart wrote it down wrong").await;
    let by = caller.clone();
    world
        .dropped("retract", move |w| async move {
            w.retract(
                &doomed.address(),
                Some("written wrong"),
                date(2026, 9, 5),
                &by,
                Some("fold-dropped"),
            )
            .await
        })
        .await;

    world
        .dropped("update_entity", |w| async move {
            w.update_entity(
                &EntityId("work:gamma".into()),
                EntityPatch {
                    name: Some("Gamma errand".into()),
                    ..Default::default()
                },
            )
            .await
        })
        .await;
    world
        .dropped("update_entity_with_claim", |w| async move {
            w.update_entity_with_claim(
                &EntityId("work:zeta".into()),
                EntityPatch {
                    name: Some("Zeta errand".into()),
                    ..Default::default()
                },
                NewFact::about(
                    EntityId("work:zeta".into()),
                    "zeta is renamed with a claim",
                    date(2026, 9, 3),
                ),
            )
            .await
        })
        .await;
    world
        .dropped("set_prose", |w| async move {
            w.set_prose(
                &EntityId("person:homer".into()),
                "Homer, and what he is for.",
                None,
            )
            .await
        })
        .await;
    world
        .dropped("rename_entity", |w| async move {
            w.rename_entity(
                &EntityId("work:gamma".into()),
                &EntityId("work:tau".into()),
                None,
                date(2026, 9, 4),
                Override::none(),
                None,
            )
            .await
        })
        .await;
    world
        .dropped("archive_entity", |w| async move {
            w.archive_entity(&EntityId("person:bart".into()), "not needed", None)
                .await
        })
        .await;
    world
        .dropped("restore_entity", |w| async move {
            w.restore_entity(&EntityId("person:bart".into()), None, None)
                .await
        })
        .await;
    let by = caller.clone();
    world
        .dropped("merge", move |w| async move {
            w.merge(
                &EntityId("person:bart".into()),
                &EntityId("person:homer".into()),
                Some("the same person"),
                date(2026, 9, 8),
                &by,
                Some("fold-dropped"),
            )
            .await
        })
        .await;
    world
        .dropped("declare_type", |w| async move {
            w.declare_type(
                DeclaredType::new(
                    "fold-ranked",
                    vec![Field::required("rank", ValueType::Number)],
                ),
                None,
            )
            .await
        })
        .await;
}
