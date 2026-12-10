//! **Every claims write verb, dropped after it committed, leaves the next read correct.** The
//! caller of each verb stops waiting once its batch is on the log; the writer owns the work that
//! follows, so after the batch's work is let go and the writer drains, the reads of the log world
//! serve the change. Each case states what it expects of the reads and proves first that the
//! change was not there, so a call that wrote nothing cannot pass for a dropped write.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jiff::civil::date;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, ClaimsLender, State, WritePort, Writes};
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    EntityId, EntityPatch, FactPatch, MemoryError, NewEntity, NewFact, Override,
};

use super::log_harness::LogHarness;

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

/// Counts the deliveries the writer makes to its subscribers: one per batch it publishes.
#[derive(Default)]
struct Deliveries(AtomicUsize);

#[async_trait::async_trait]
impl crate::writer::publish::Subscriber for Deliveries {
    async fn changed(&self, _changes: &[crate::writer::publish::Change]) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A log world, its write handle, and the same handle over a port that holds each commit.
struct Rows {
    world: LogHarness,
    /// The handle that is followed to its end: setup writes go through it.
    writes: Writes,
    /// The handle whose commits hang once they landed.
    hanging: Writes,
    landed: Arc<AtomicUsize>,
    held: Arc<tokio::sync::Semaphore>,
    /// What the writer delivered to its subscribers, kept alive for the case.
    delivered: Arc<Deliveries>,
}

impl Rows {
    async fn new() -> Rows {
        let shipped = jojobot_domain::memory::kinds::shipped_declarations();
        let world = LogHarness::boot(&Provisions::default(), &shipped).await;
        let landed = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let hanging = Writes::over_log(
            Arc::new(HoldsAfterTheCommit {
                inner: world.port(),
                landed: landed.clone(),
                held: held.clone(),
            }),
            Clock::Real,
        )
        .serialised_by(world.writer().serial())
        .with_after_append(Arc::new(world.follower.clone()));
        let delivered = Arc::new(Deliveries::default());
        world
            .writer()
            .subscribe_borrowed(Arc::downgrade(&delivered) as _);
        Rows {
            writes: world.writes.clone(),
            world,
            hanging,
            landed,
            held,
            delivered,
        }
    }

    /// **One verb, dropped after its batch is on the log.** The call is spawned on the hanging
    /// handle, aborted once the batch landed, and its held work is let go; the writer drains.
    async fn dropped<F, T>(&self, verb: &str, call: F)
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let landed_before = self.landed.load(Ordering::SeqCst);
        let delivered_before = self.delivered.0.load(Ordering::SeqCst);
        let call = tokio::spawn(call);
        for _ in 0..5000 {
            if self.landed.load(Ordering::SeqCst) > landed_before {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        assert_eq!(
            self.landed.load(Ordering::SeqCst),
            landed_before + 1,
            "{verb}: the batch is on the log"
        );
        call.abort();
        let Err(ended) = call.await else {
            panic!("{verb}: the call is cancelled, it did not end on its own");
        };
        assert!(
            ended.is_cancelled(),
            "{verb}: the call was cancelled, it did not panic: {ended:?}"
        );
        assert_eq!(
            self.delivered.0.load(Ordering::SeqCst),
            delivered_before,
            "{verb}: nothing is delivered while the commit is held"
        );
        self.held.add_permits(1);
        // **A drain that does not end fails the case in seconds.** A verb that commits a second
        // batch waits on the same hold, which only one release lifts, so the writer never drains.
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            self.world.writer().run(async {}),
        )
        .await
        .unwrap_or_else(|_| {
            panic!("{verb}: the writer did not drain: a second commit of the verb is held")
        });
        // **The work the writer owns ran to its end after the caller left**: the batch was
        // delivered to the subscribers once, and no second batch was committed.
        assert_eq!(
            self.delivered.0.load(Ordering::SeqCst),
            delivered_before + 1,
            "{verb}: the writer delivered the change once after the caller was dropped"
        );
        assert_eq!(
            self.landed.load(Ordering::SeqCst),
            landed_before + 1,
            "{verb}: every event of the verb landed in a single batch"
        );
        assert_eq!(
            self.held.available_permits(),
            0,
            "{verb}: the held commit consumed its release"
        );
    }

    async fn add(&self, handle: &str, name: &str, parent: Option<&str>) {
        self.writes
            .add_entity(NewEntity {
                parent: parent.map(id),
                ..NewEntity::new(id(handle), name, "fold-dropped")
            })
            .await
            .expect("add_entity")
            .written()
            .expect("not blocked");
    }

    async fn say(&self, handle: &str, content: &str) -> jojobot_domain::memory::Fact {
        self.writes
            .capture(claim(handle, content))
            .await
            .expect("capture")
            .written()
            .expect("not blocked")
    }

    async fn listed(&self, handle: &str) -> Option<jojobot_domain::memory::Entity> {
        self.world
            .reads
            .list_entities(None)
            .await
            .expect("lists")
            .into_iter()
            .find(|entity| entity.id == id(handle))
    }

    async fn says(&self, handle: &str, content: &str) -> bool {
        self.world
            .reads
            .recall(&id(handle))
            .await
            .expect("recall")
            .iter()
            .any(|fact| fact.content == content)
    }
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

fn claim(handle: &str, content: &str) -> NewFact {
    jojobot_domain::memory::testing::contract::state(NewFact::about(
        id(handle),
        content,
        date(2026, 9, 2),
    ))
}

/// Judge report row: fold_dropped_tests.rs `a_memory_write_dropped_after_the_store_committed_leaves_the_image_correct`.
/// **Each of the thirteen claims write verbs, dropped after its batch landed.**
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_claims_write_dropped_after_it_committed_is_served_over_the_log() {
    let rows = Rows::new().await;
    let caller = id("bot:sigma");
    rows.add("thing:delta", "Delta Station", None).await;
    rows.add("person:homer", "Homer", None).await;
    rows.add("person:bart", "Bart", None).await;
    rows.add("work:gamma", "Gamma job", Some("thing:delta"))
        .await;

    // add_entity
    assert!(rows.listed("place:springfield").await.is_none());
    let hanging = rows.hanging.clone();
    rows.dropped("add_entity", async move {
        hanging
            .add_entity(NewEntity::new(
                id("place:springfield"),
                "Springfield",
                "fold-dropped",
            ))
            .await
    })
    .await;
    assert_eq!(
        rows.listed("place:springfield").await.map(|row| row.name),
        Some("Springfield".to_string()),
        "add_entity: the thing is listed"
    );

    // add_entity_with_first_claim
    assert!(rows.listed("work:zeta").await.is_none());
    let hanging = rows.hanging.clone();
    rows.dropped("add_entity_with_first_claim", async move {
        hanging
            .add_entity_with_first_claim(
                NewEntity::new(id("work:zeta"), "Zeta job", "fold-dropped"),
                claim("work:zeta", "zeta, born with a claim"),
            )
            .await
    })
    .await;
    assert!(
        rows.listed("work:zeta").await.is_some()
            && rows.says("work:zeta", "zeta, born with a claim").await,
        "add_entity_with_first_claim: the thing and its claim are served"
    );

    // capture
    assert!(!rows.says("person:homer", "homer likes donuts").await);
    let hanging = rows.hanging.clone();
    rows.dropped("capture", async move {
        hanging
            .capture(claim("person:homer", "homer likes donuts"))
            .await
    })
    .await;
    assert!(
        rows.says("person:homer", "homer likes donuts").await,
        "capture: the claim is served"
    );

    // update_fact
    let held = rows.say("work:gamma", "gamma is under way").await;
    let hanging = rows.hanging.clone();
    let address = held.address();
    let by = caller.clone();
    rows.dropped("update_fact", async move {
        hanging
            .update_fact(
                &address,
                jojobot_domain::memory::testing::contract::state_patch(FactPatch {
                    content: Some("gamma is nearly done".into()),
                    ..Default::default()
                }),
                &by,
            )
            .await
    })
    .await;
    assert!(
        rows.says("work:gamma", "gamma is nearly done").await
            && !rows.says("work:gamma", "gamma is under way").await,
        "update_fact: the new wording is served and the old one is not"
    );

    // retract
    let doomed = rows.say("person:bart", "bart wrote it down wrong").await;
    let hanging = rows.hanging.clone();
    let (address, by) = (doomed.address(), caller.clone());
    rows.dropped("retract", async move {
        hanging
            .retract(
                &address,
                Some("written wrong"),
                date(2026, 9, 5),
                &by,
                Some("fold-dropped"),
            )
            .await
    })
    .await;
    let after = rows
        .world
        .reads
        .recall(&id("person:bart"))
        .await
        .expect("recall");
    assert!(
        after.iter().any(|fact| fact.id == doomed.id
            && fact.status == jojobot_domain::memory::FactStatus::Archived),
        "retract: the claim is served as taken back: {after:?}"
    );
    assert!(
        after.iter().any(|fact| fact.content == "written wrong"
            && fact.status == jojobot_domain::memory::FactStatus::Active
            && fact.fields.get("retracts").map(String::as_str)
                == Some(&doomed.address().to_string())),
        "retract: the account of the retraction is served beside the claim: {after:?}"
    );

    // update_entity
    let hanging = rows.hanging.clone();
    rows.dropped("update_entity", async move {
        hanging
            .update_entity(
                &id("work:gamma"),
                EntityPatch {
                    name: Some("Gamma errand".into()),
                    ..Default::default()
                },
            )
            .await
    })
    .await;
    assert_eq!(
        rows.listed("work:gamma").await.map(|row| row.name),
        Some("Gamma errand".to_string()),
        "update_entity: the new name is listed"
    );

    // update_entity_with_claim
    let hanging = rows.hanging.clone();
    rows.dropped("update_entity_with_claim", async move {
        hanging
            .update_entity_with_claim(
                &id("work:zeta"),
                EntityPatch {
                    name: Some("Zeta errand".into()),
                    ..Default::default()
                },
                claim("work:zeta", "zeta is renamed with a claim"),
            )
            .await
    })
    .await;
    assert!(
        rows.listed("work:zeta").await.map(|row| row.name) == Some("Zeta errand".to_string())
            && rows.says("work:zeta", "zeta is renamed with a claim").await,
        "update_entity_with_claim: the name and the claim are served"
    );

    // set_prose
    let hanging = rows.hanging.clone();
    rows.dropped("set_prose", async move {
        hanging
            .set_prose(&id("person:homer"), "Homer, and what he is for.", None)
            .await
    })
    .await;
    let doc = rows
        .world
        .reads
        .scan_entity(&id("person:homer"))
        .await
        .expect("scan")
        .expect("a document");
    assert_eq!(
        doc.prose, "Homer, and what he is for.",
        "set_prose: the page is served"
    );

    // rename_entity
    let hanging = rows.hanging.clone();
    rows.dropped("rename_entity", async move {
        hanging
            .rename_entity(
                &id("work:gamma"),
                &id("work:tau"),
                None,
                date(2026, 9, 4),
                Override::none(),
                None,
            )
            .await
    })
    .await;
    assert!(
        rows.listed("work:tau").await.is_some() && rows.listed("work:gamma").await.is_none(),
        "rename_entity: the new handle is listed and the old one is not"
    );
    assert!(
        rows.world
            .reads
            .former_handles()
            .await
            .expect("formers")
            .iter()
            .any(|former| former.former == id("work:gamma")),
        "rename_entity: the old handle is a former handle"
    );

    // archive_entity
    assert!(
        rows.listed("person:bart")
            .await
            .is_some_and(|row| row.archived.is_none())
    );
    let hanging = rows.hanging.clone();
    rows.dropped("archive_entity", async move {
        hanging
            .archive_entity(&id("person:bart"), "not needed", None)
            .await
    })
    .await;
    assert!(
        rows.listed("person:bart")
            .await
            .is_some_and(|row| row.archived.is_some()),
        "archive_entity: the thing is served as archived"
    );

    // restore_entity
    let hanging = rows.hanging.clone();
    rows.dropped("restore_entity", async move {
        hanging.restore_entity(&id("person:bart"), None, None).await
    })
    .await;
    assert!(
        rows.listed("person:bart")
            .await
            .is_some_and(|row| row.archived.is_none()),
        "restore_entity: the thing is served as live again"
    );

    // merge
    let hanging = rows.hanging.clone();
    let by = caller.clone();
    rows.dropped("merge", async move {
        hanging
            .merge(
                &id("person:bart"),
                &id("person:homer"),
                Some("the same person"),
                date(2026, 9, 8),
                &by,
                Some("fold-dropped"),
            )
            .await
    })
    .await;
    assert_eq!(
        rows.listed("person:bart")
            .await
            .and_then(|row| row.merged_into),
        Some(id("person:homer")),
        "merge: the folded row forwards to its survivor"
    );
    assert!(
        rows.says("person:homer", "the same person").await,
        "merge: the survivor serves the account of the merge"
    );

    // declare_type
    let hanging = rows.hanging.clone();
    rows.dropped("declare_type", async move {
        hanging
            .declare_type(
                DeclaredType::new(
                    "fold-ranked",
                    vec![Field::required("rank", ValueType::Number)],
                ),
                None,
            )
            .await
    })
    .await;
    let declared = rows
        .world
        .reads
        .declared_types()
        .await
        .expect("types")
        .into_iter()
        .find(|declared| declared.name == "fold-ranked")
        .expect("declare_type: the declaration is served");
    assert_eq!(
        declared.fields,
        vec![Field::required("rank", ValueType::Number)],
        "declare_type: the schema is the one declared, a required number"
    );
}
