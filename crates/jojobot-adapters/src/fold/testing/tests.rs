use super::*;
use jiff::civil::date;
use jojobot_domain::log::claims::{ClaimsLender, State, WritePort, Writes};
use jojobot_domain::memory::testing::contract;
use jojobot_domain::memory::types::{Field, ValueType};
use jojobot_domain::memory::{EntityPatch, FactId, NewEntity, NewFact};
use std::collections::BTreeMap;

fn alpha() -> EntityId {
    EntityId::person("person:alpha")
}

fn beta() -> EntityId {
    EntityId::person("person:beta")
}

async fn seeded(store: &Writes, id: &EntityId, name: &str) {
    store
        .add_entity(NewEntity::new(id.clone(), name, "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
}

/// **A capture whose caller stopped waiting after the store committed is in
/// the image.** The write landed and the future that would have followed it
/// was dropped. A read from the image must still answer as the store does.
#[tokio::test]
async fn a_capture_dropped_after_the_store_committed_is_in_the_image() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    let held = Arc::new(HoldsFirstAppend::new(world.port(), true));
    let writes = world.writes_over(held.clone(), jojobot_domain::clock::Clock::Real);
    let waited = crate::fold_dropped_tests::cancelled_after_commit(
        held.stalled.notified(),
        writes.capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("due_on".to_string(), "2026-09-14".to_string())]),
            ..NewFact::about(alpha(), "written, then the caller left", date(2026, 9, 1))
        })),
    )
    .await;
    assert!(waited.is_err(), "the capture is cancelled: {waited:?}");
    held.released.notify_one();
    world.writer().drain().await;
    let replay = crate::testing::log_harness::LogHarness::boot_over(
        world.log().clone(),
        &Default::default(),
        &[],
    )
    .await;
    let in_store = replay
        .reads
        .fields(&alpha())
        .await
        .expect("the store answers");
    assert_eq!(
        in_store.get("due_on").map(String::as_str),
        Some("2026-09-14"),
        "the capture committed in the store"
    );

    let in_image = world
        .reads
        .fields(&alpha())
        .await
        .expect("the image answers");
    assert_eq!(in_image, in_store, "the image misses a committed capture");
    let claims = world.reads.recall(&alpha()).await.expect("recall ok");
    assert!(
        claims.iter().any(|f| f.content.contains("the caller left")),
        "the image does not hold the claim: {claims:?}"
    );
}

/// **The writes of a claim a survivor cannot serve are built from the State**, for
/// that claim alone: the answer is the store's own, non-empty, and no call reaches
/// the store.
#[tokio::test]
async fn the_writes_of_a_claim_a_survivor_cannot_serve_are_read_from_the_state() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    seeded(&world.writes, &beta(), "Beta").await;
    let landed = world
        .writes
        .capture(NewFact::about(beta(), "plays the cornet", date(2026, 9, 1)))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    world
        .writes
        .merge(
            &beta(),
            &alpha(),
            Some("filed twice"),
            date(2026, 9, 2),
            &EntityId("bot:sigma".into()),
            Some("run"),
        )
        .await
        .expect("merge ok");
    // The emitted claim body is the shape a row writer produces. Damage leaves one
    // under the folded key after the merge; another on the survivor shares its label.
    use jojobot_domain::log::RecordId;
    use jojobot_domain::log::claims::emit::{self, Origin, Served};
    let stray = FactAddress::new(beta(), FactId("f100".into()));
    let mut events = Vec::new();
    for (home, words, record) in [
        (beta(), "a stray claim", "stray-record"),
        (alpha(), "a survivor claim", "survivor-record"),
    ] {
        let fact = Fact {
            id: stray.local.clone(),
            home: home.clone(),
            subject: home.clone(),
            content: words.into(),
            ..landed.clone()
        };
        let object =
            world.read_claims(|state| state.stored_object_named(&home).expect("stored").clone());
        let body = emit::claim_body(
            &fact,
            Served {
                home: object,
                label: stray.local.0.clone(),
                edge: None,
                derived_from: None,
                refs: vec![],
                stands_for: vec![],
            },
        );
        events.push(emit::claim_write(
            RecordId(record.into()),
            1,
            body,
            &Origin::default(),
        ));
    }
    world.submit_events(events).await;
    let replay = crate::testing::log_harness::LogHarness::boot_over(
        world.log().clone(),
        &Default::default(),
        &[],
    )
    .await;
    assert!(
        world
            .reads
            .unmapped_claims(&alpha())
            .await
            .expect("reads")
            .len()
            == 1,
        "the survivor names the stray claim, so the case reaches the branch"
    );

    let from_image = world
        .reads
        .claim_history(&stray)
        .await
        .expect("the address reads");
    assert_eq!(
        from_image,
        replay
            .reads
            .claim_history(&stray)
            .await
            .expect("the store reads"),
        "the fold answers what the store answers"
    );
    assert_eq!(from_image.len(), 1, "the claim has its one write");
    assert_eq!(from_image[0].content, "a stray claim");
    let survivor = world
        .reads
        .claim_history(&FactAddress::new(alpha(), stray.local))
        .await
        .expect("survivor history");
    assert_eq!(survivor[0].content, "a survivor claim");
}

/// A merged handle serves its survivor's fields and children. Its own document
/// remains an empty forwarding stub, rather than a second copy of those claims.
#[tokio::test]
async fn merge_moves_the_fold_to_the_survivor() {
    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let world = crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &shipped,
    )
    .await;
    for (id, name) in [(alpha(), "Alpha"), (beta(), "Beta")] {
        world
            .writes
            .add_entity(NewEntity::new(id, name, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    let child = EntityId::person("person:gamma");
    let mut entity = NewEntity::new(child.clone(), "Gamma", "user-named");
    entity.parent = Some(alpha());
    world
        .writes
        .add_entity(entity)
        .await
        .expect("add child ok")
        .written()
        .expect("not blocked");

    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("due_on".to_string(), "2026-09-14".to_string())]),
            ..NewFact::about(alpha(), "alpha's own due date", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    world
        .writes
        .merge(
            &alpha(),
            &beta(),
            Some("same thing"),
            date(2026, 9, 10),
            &EntityId::person("person:gamma"),
            None,
        )
        .await
        .expect("merge ok");

    let survivor = world.reads.fields(&beta()).await.expect("fields ok");
    let duplicate = world
        .reads
        .scan_entity(&alpha())
        .await
        .expect("scan ok")
        .expect("the duplicate document");
    assert!(
        duplicate.facts.is_empty(),
        "the duplicate has no own claims"
    );
    assert!(
        duplicate.fields.is_empty(),
        "the duplicate has no own fields"
    );
    assert_eq!(
        world.reads.fields(&alpha()).await.expect("fields ok"),
        survivor,
        "the duplicate handle serves the survivor's fields"
    );
    assert_eq!(
        survivor.get("due_on"),
        Some(&"2026-09-14".to_string()),
        "the survivor must now hold what moved, positive case"
    );
    assert_eq!(
        survivor,
        world
            .reads
            .scan_entity(&beta())
            .await
            .expect("scan ok")
            .expect("the survivor document")
            .fields,
        "the folded answer must equal the scanned answer"
    );
    assert_eq!(
        world.reads.children(&beta()).await.expect("children read"),
        vec![child]
    );
    assert_eq!(
        world.reads.children(&alpha()).await.expect("children read"),
        world.reads.children(&beta()).await.expect("children read"),
        "the duplicate handle serves the survivor's children"
    );
}

/// The fold forwards which keys of a record the store holds off the thing.
#[tokio::test]
async fn the_fold_forwards_the_keys_a_switched_store_holds_off_a_thing() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let memory = crate::testing::log_memory::LogMemory::of(&world);
    contract::own_fields_stay_while_settings_and_computed_keys_reach(&memory).await;
}

/// Holds one append before or after its commit, so each case controls the exact boundary.
struct HoldsFirstAppend {
    inner: Arc<dyn WritePort>,
    first: AtomicBool,
    after_commit: bool,
    stalled: tokio::sync::Notify,
    released: tokio::sync::Notify,
}

impl HoldsFirstAppend {
    fn new(inner: Arc<dyn WritePort>, after_commit: bool) -> Self {
        Self {
            inner,
            first: AtomicBool::new(true),
            after_commit,
            stalled: tokio::sync::Notify::new(),
            released: tokio::sync::Notify::new(),
        }
    }

    async fn hold(&self) {
        self.stalled.notify_one();
        self.released.notified().await;
    }
}

impl ClaimsLender for HoldsFirstAppend {
    fn lend(&self, read: &mut dyn FnMut(&State)) -> bool {
        jojobot_domain::log::claims::ClaimsLender::lend(self.inner.as_ref(), read)
    }
}

impl jojobot_domain::log::projection::FamilyLender for HoldsFirstAppend {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl WritePort for HoldsFirstAppend {
    async fn settle(&self) -> Result<(), MemoryError> {
        self.inner.settle().await
    }
    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }
    fn app_attempt(
        &self,
        key: &jojobot_domain::request::events::AppKey,
    ) -> Result<Option<(String, jojobot_domain::app::AppReceipt)>, MemoryError> {
        self.inner.app_attempt(key)
    }
    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        ledger: Vec<jojobot_domain::request::events::LedgerEvent>,
        claims: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
        at: jiff::Timestamp,
    ) -> Result<(), MemoryError> {
        let first = self.first.swap(false, Ordering::SeqCst);
        if first && !self.after_commit {
            self.hold().await;
        }
        self.inner.submit(receipt, ledger, claims, at).await?;
        if first && self.after_commit {
            self.hold().await;
        }
        Ok(())
    }
}

/// **Two writes reach the State, and so the image, in the order they reached the
/// store.** A writes `due_on = A` and is held inside the store. B tries to write
/// `due_on = B` meanwhile. B waits for A's whole write and refresh; if it ran
/// through, the refresh of A could land after B's and the image would serve the
/// earlier value for ever. The store, the State and the image end at B.
#[tokio::test]
async fn a_second_write_waits_for_the_first_and_the_image_ends_at_the_later_value() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    seeded(&world.writes, &alpha(), "Alpha").await;
    let held = Arc::new(HoldsFirstAppend::new(world.port(), false));
    let writes = world.writes_over(held.clone(), jojobot_domain::clock::Clock::Real);
    let write = |value: &'static str, day: i8| {
        let writes = writes.clone();
        tokio::spawn(async move {
            writes
                .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                    fields: BTreeMap::from([("due_on".to_string(), value.to_string())]),
                    ..NewFact::about(alpha(), format!("{value} writes"), date(2026, 9, day))
                }))
                .await
        })
    };
    let a = write("A", 1);
    held.stalled.notified().await;
    let b = write("B", 2);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(!b.is_finished(), "B ran through while A was held");
    assert_eq!(
        world
            .reads
            .fields(&alpha())
            .await
            .expect("fields ok")
            .get("due_on"),
        None,
        "B has not reached the store while A holds the door"
    );
    held.released.notify_one();
    for task in [a, b] {
        task.await
            .expect("the task did not panic")
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let replay = crate::testing::log_harness::LogHarness::boot_over(
        world.log().clone(),
        &Default::default(),
        &[],
    )
    .await;
    for (who, fields) in [
        ("the image", world.reads.fields(&alpha()).await),
        ("the store", replay.reads.fields(&alpha()).await),
    ] {
        assert_eq!(
            fields.expect("fields ok").get("due_on"),
            Some(&"B".to_string()),
            "{who} ends at the later write"
        );
    }
}

/// **Declaring a fold changes what already-cached writes answer, not
/// only writes made afterwards.** `folded_fields` interprets a thing's
/// existing writes against the CURRENT declarations every time it runs;
/// a cache that answered from a snapshot taken under the old
/// declaration would go on answering wrongly for ever, since nothing
/// ever touches this entity's own key again to trigger a normal
/// refresh.
///
/// The worked example: write, write, read (newest-write-wins, since
/// nothing is declared), declare `laps` a counter, read again (the SAME
/// two writes now sum).
#[tokio::test]
async fn declaring_a_counter_changes_what_the_same_two_writes_already_fold_to() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(alpha(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");

    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("laps".to_string(), "1".to_string())]),
            ..NewFact::about(alpha(), "lap one", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("laps".to_string(), "1".to_string())]),
            ..NewFact::about(alpha(), "lap two", date(2026, 9, 2))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    assert_eq!(
        world
            .reads
            .fields(&alpha())
            .await
            .expect("fields ok")
            .get("laps"),
        Some(&"1".to_string()),
        "undeclared, laps folds newest-write-wins: the second write alone",
    );

    world
        .writes
        .declare_type(
            types::DeclaredType::new("running", vec![types::Field::summing("laps")]),
            None,
        )
        .await
        .expect("declare ok");

    assert_eq!(
        world
            .reads
            .fields(&alpha())
            .await
            .expect("fields ok")
            .get("laps"),
        Some(&"2".to_string()),
        "declared a counter, the same two writes now sum to two",
    );
}

/// **The store resolves a stale handle through its own rename history;
/// the cache answered first, and answered wrong.** Read once under a
/// handle, rename, write again under the new one, then ask by the OLD
/// handle again: the answer must be what the thing holds NOW, not a
/// photograph of what it held the moment before the rename — with no
/// error and no notice, since the miss this relies on is silent by
/// design.
#[tokio::test]
async fn a_rename_drops_the_old_handles_entry_so_it_answers_current_data() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .add_entity(NewEntity::new(alpha(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");

    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("due_on".to_string(), "before".to_string())]),
            ..NewFact::about(alpha(), "before the rename", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    // Read under the old handle before the rename — the same read a
    // caller holding it would make, and what populates the cache entry
    // this fix has to drop.
    assert_eq!(
        world
            .reads
            .fields(&alpha())
            .await
            .expect("fields ok")
            .get("due_on"),
        Some(&"before".to_string()),
    );

    let gamma = EntityId::person("person:gamma");
    world
        .writes
        .rename_entity(
            &alpha(),
            &gamma,
            None,
            date(2026, 9, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");

    // A write under the CURRENT handle, after the rename.
    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("due_on".to_string(), "after".to_string())]),
            ..NewFact::about(gamma.clone(), "after the rename", date(2026, 9, 3))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");

    assert_eq!(
        world
            .reads
            .fields(&alpha())
            .await
            .expect("fields ok")
            .get("due_on"),
        Some(&"after".to_string()),
        "the old handle must resolve through history to CURRENT data, not the snapshot the \
         cache took before the rename",
    );
}

/// **A rename leaves no cached copy of a field that names the old handle.**
/// A field naming a thing is served under the handle the thing answers to
/// now, and the fold caches what it served, so the copy cached for the thing
/// that holds the field still says the old spelling after the rename. The
/// fold drops it, which is why a read of a thing's fields needs nothing
/// further to resolve a reference.
#[tokio::test]
async fn a_rename_drops_the_cached_fields_that_name_the_old_handle() {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .declare_type(
            DeclaredType::new(
                "fold-pointing",
                vec![Field::new("friend", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let gamma = EntityId::person("person:gamma");
    let holder = EntityId::person("person:kenny");
    for (id, name) in [(&alpha(), "Alpha"), (&holder, "Kenny")] {
        world
            .writes
            .add_entity(NewEntity::new(id.clone(), name, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    world
        .writes
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: BTreeMap::from([("friend".to_string(), alpha().to_string())]),
            ..NewFact::about(holder.clone(), "has a friend", date(2026, 9, 1))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    // The holder is read once, so it has a cached copy to be dropped.
    assert_eq!(
        world
            .reads
            .fields(&holder)
            .await
            .expect("fields ok")
            .get("friend"),
        Some(&alpha().to_string()),
    );

    world
        .writes
        .rename_entity(
            &alpha(),
            &gamma,
            None,
            date(2026, 9, 2),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");

    assert_eq!(
        world
            .reads
            .fields(&holder)
            .await
            .expect("fields ok")
            .get("friend"),
        Some(&gamma.to_string()),
        "the holder's cached copy still names the handle the friend wore before the rename"
    );
}

/// An edit that changes no handle keeps the existing holders without asking
/// the store to read them all again.
#[tokio::test]
async fn entity_writes_patch_referring_without_asking_for_unchanged_names() {
    let world = a_store_with_links().await;
    let before = world
        .reads
        .referring_to(&alpha())
        .await
        .expect("store answers");

    world
        .writes
        .update_entity(
            &EntityId::person("person:stan"),
            EntityPatch {
                name: Some("Stan Marsh".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("edit ok")
        .written()
        .expect("not blocked");
    assert_eq!(
        world
            .reads
            .referring_to(&alpha())
            .await
            .expect("fold answers"),
        before,
        "the holders and their order stay the same"
    );
}

/// Entity changes keep the store's records, including their holder order, in
/// every list; a claim written with an entity change also adds its new links.
#[tokio::test]
async fn entity_writes_keep_referring_lists_equal_to_the_store() {
    let world = a_store_with_links().await;
    let stan = EntityId::person("person:stan");
    let gamma = EntityId::person("person:gamma");
    let milhouse = EntityId::person("person:milhouse");
    let butters = EntityId::person("person:butters");
    let marjorine = EntityId::person("person:marjorine");
    let targets = [
        alpha(),
        beta(),
        gamma.clone(),
        milhouse.clone(),
        butters.clone(),
        marjorine.clone(),
    ];
    async fn check(
        world: &crate::testing::log_harness::LogHarness,
        targets: &[EntityId],
        after: &str,
    ) {
        let replay = crate::testing::log_harness::LogHarness::boot_over(
            world.log().clone(),
            &Default::default(),
            &[],
        )
        .await;
        for target in targets {
            assert_eq!(
                world
                    .reads
                    .referring_to(target)
                    .await
                    .expect("fold answers"),
                replay
                    .reads
                    .referring_to(target)
                    .await
                    .expect("store answers"),
                "{target} after {after}"
            );
        }
    }
    assert_eq!(world.reads.referring_to(&alpha()).await.unwrap().len(), 2);
    check(&world, &targets, "fill").await;
    world
        .writes
        .add_entity(NewEntity::new(milhouse, "Milhouse", "user-named"))
        .await
        .unwrap()
        .written()
        .expect("add lands");
    check(&world, &targets, "add").await;
    world
        .writes
        .update_entity(
            &stan,
            EntityPatch {
                source: Some("entity-parity".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .unwrap()
        .written()
        .expect("update lands");
    check(&world, &targets, "update").await;
    world
        .writes
        .archive_entity(&stan, "set aside", None)
        .await
        .unwrap();
    check(&world, &targets, "archive").await;
    world
        .writes
        .restore_entity(&stan, None, None)
        .await
        .unwrap();
    check(&world, &targets, "restore").await;
    world
        .writes
        .set_prose(&stan, "A friend's page.", None)
        .await
        .unwrap();
    check(&world, &targets, "set_prose").await;
    world
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(butters.clone(), "Butters", "user-named"),
            contract::state(NewFact {
                fields: BTreeMap::from([("friend".into(), alpha().to_string())]),
                ..NewFact::about(butters, "has a friend", date(2026, 9, 2))
            }),
        )
        .await
        .unwrap()
        .written()
        .expect("first claim lands");
    check(&world, &targets, "add with first claim").await;
    assert_eq!(world.reads.referring_to(&alpha()).await.unwrap().len(), 3);
    world
        .writes
        .update_entity_with_claim(
            &stan,
            EntityPatch {
                source: Some("entity-with-claim".into()),
                ..EntityPatch::default()
            },
            contract::state(NewFact {
                fields: BTreeMap::from([("friend".into(), gamma.to_string())]),
                ..NewFact::about(stan.clone(), "another friend", date(2026, 9, 3))
            }),
        )
        .await
        .unwrap()
        .written()
        .expect("edit with claim lands");
    check(&world, &targets, "update with claim").await;
    assert_eq!(world.reads.referring_to(&gamma).await.unwrap().len(), 1);
    world
        .writes
        .rename_entity(
            &gamma,
            &marjorine,
            None,
            date(2026, 9, 4),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .unwrap()
        .written()
        .expect("rename lands");
    check(&world, &targets, "rename").await;
}

/// A store with the links the two cases below read: two holders of the friend
/// field point at alpha, one at beta, and gamma has no holder.
async fn a_store_with_links() -> crate::testing::log_harness::LogHarness {
    let world = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    world
        .writes
        .declare_type(
            DeclaredType::new(
                "fill-pointing",
                vec![Field::new("friend", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the type is declared");
    let kenny = EntityId::person("person:kenny");
    let stan = EntityId::person("person:stan");
    for (id, name) in [
        (alpha(), "Alpha"),
        (beta(), "Beta"),
        (EntityId::person("person:gamma"), "Gamma"),
        (kenny.clone(), "Kenny"),
        (stan.clone(), "Stan"),
    ] {
        world
            .writes
            .add_entity(NewEntity::new(id, name, "user-named"))
            .await
            .expect("add ok")
            .written()
            .expect("not blocked");
    }
    for (holder, friend) in [(&kenny, alpha()), (&stan, alpha()), (&stan, beta())] {
        world
            .writes
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                fields: BTreeMap::from([("friend".to_string(), friend.to_string())]),
                ..NewFact::about(holder.clone(), "has a friend", date(2026, 9, 1))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    world
}
