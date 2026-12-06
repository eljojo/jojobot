//! **After an entity writer commits, the claims State answers what the store
//! answers for the touched thing.** The oracle is the claims import: it reads the
//! store's rows and says what object each row is, by a path of its own (the full
//! reader, not the single-row read a writer emits from). Each case runs the writer
//! inside a writer job, so its events join the transaction's one batch, and then
//! compares the State the seam holds with the import's reading of the store.

use jiff::civil::date;
use jojobot_domain::log::ObjectId;
use jojobot_domain::memory::{EntityId, EntityPatch, MemoryError, NewEntity, Override};

use super::DoltMemory;
use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::Writer;

struct World {
    _scratch: Scratch,
    server: Dolt,
    memory: DoltMemory,
    store: sqlx::MySqlPool,
    writer: Writer,
}

async fn world(name: &str) -> World {
    world_over(name, true).await
}

/// A world over a database with a completed claims import, or without one for a
/// case that runs the import itself.
async fn world_over(name: &str, imported: bool) -> World {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = match imported {
        true => {
            let pool = migrated_database(&server, "alpha").await.unwrap();
            crate::testing::begin_fresh_log(&pool).await;
            pool
        }
        false => migrated_database(&server, "alpha").await.unwrap(),
    };
    if imported {
        crate::testing::declare_shipped_kinds_in_the_log(&store).await;
    }
    World {
        _scratch: scratch,
        server,
        memory: DoltMemory::open(store.clone()).journaled(),
        store,
        writer: Writer::default(),
    }
}

impl World {
    async fn writes(&self) -> jojobot_domain::log::claims::Writes {
        crate::testing::open_seam(&self.writer, &self.store).await;
        jojobot_domain::log::claims::Writes::over_log(
            self.writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(self.writer.serial())
    }

    /// Run a write as a job of the writer, so it joins the log.
    async fn job<T: Send + 'static>(
        &self,
        work: impl std::future::Future<Output = T> + Send + 'static,
    ) -> T {
        self.writer.run(work).await
    }
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

#[tokio::test]
async fn a_loop_among_the_merges_refuses_the_write_and_commits_nothing() {
    use crate::testing::log_harness::LogHarness;
    use jojobot_domain::log::claims::{ClaimEvent, MovedRecord};
    use jojobot_domain::log::{Event, LogStore, Position};
    use jojobot_domain::memory::{FactPatch, NewFact};
    for variant in 0..4 {
        let harness = LogHarness::boot(&Default::default(), &[]).await;
        let alpha = id("person:alpha");
        let beta = id("thing:omega");
        for (handle, name) in [(&alpha, "Alpha"), (&beta, "Omega")] {
            harness
                .writes
                .add_entity(NewEntity::new(handle.clone(), name, "fixture"))
                .await
                .expect("add")
                .written()
                .expect("not blocked");
        }
        let off_chain = id("person:sigma");
        harness
            .writes
            .add_entity(NewEntity::new(off_chain.clone(), "Sigma", "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        let off_chain_claim = harness
            .writes
            .capture(NewFact::about(
                off_chain.clone(),
                "a claim off the loop",
                date(2026, 9, 1),
            ))
            .await
            .expect("capture")
            .written()
            .expect("not blocked")
            .address();
        let held = harness
            .writes
            .capture(NewFact::about(alpha.clone(), "one claim", date(2026, 9, 1)))
            .await
            .expect("capture")
            .written()
            .expect("not blocked")
            .address();
        let (alpha_key, beta_key, record) = harness.read_claims(|state| {
            (
                state
                    .resolve(alpha.as_str())
                    .expect("Alpha is held")
                    .clone(),
                state.resolve(beta.as_str()).expect("Omega is held").clone(),
                state
                    .claim_at(&held.to_string())
                    .expect("the claim is held")
                    .record
                    .clone(),
            )
        });
        let pairs = if variant == 0 || variant == 2 {
            vec![(alpha_key.clone(), alpha_key.clone(), held.local.to_string())]
        } else {
            vec![
                (alpha_key.clone(), beta_key.clone(), "x1".into()),
                (beta_key.clone(), alpha_key.clone(), held.local.to_string()),
            ]
        };
        let events = pairs
            .into_iter()
            .map(|(folded, survivor, label)| Event {
                event_kind: String::new(),
                meaning_version: 1,
                actor: None,
                run: None,
                session_card: None,
                request: None,
                part: None,
                occurred_at: None,
                written_at: Some(jiff::Timestamp::now()),
                imported_source_time: None,
                payload: ClaimEvent::ObjectsMerged {
                    folded,
                    survivor,
                    records: if variant < 2 {
                        vec![]
                    } else {
                        vec![MovedRecord {
                            record: record.clone(),
                            label,
                        }]
                    },
                    writes: vec![],
                },
            })
            .collect();
        harness.submit_events(events).await;
        let before = harness
            .log()
            .read_from(Position(0), 1000)
            .await
            .expect("the log reads")
            .len();
        let refused = if variant < 2 {
            let mut fact =
                NewFact::about(alpha.clone(), "a write the loop refuses", date(2026, 9, 4));
            fact.fields.insert("mood".into(), "calm".into());
            fact.sets.insert("mood".into());
            harness.writes.capture(fact).await.map(|_| ())
        } else {
            harness
                .writes
                .update_fact(
                    &held,
                    FactPatch {
                        content: Some("a revision the loop refuses".into()),
                        ..Default::default()
                    },
                    &id(jojobot_domain::memory::ASSISTANT),
                )
                .await
                .map(|_| ())
        };
        assert!(
            matches!(refused, Err(MemoryError::StoredDamage { .. })),
            "variant {variant} refuses the write as stored damage: {refused:?}"
        );
        let walked = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            if variant < 2 {
                harness.reads.fields(&alpha).await.map(|_| ())
            } else {
                harness.reads.moved_address(&held).await.map(|_| ())
            }
        })
        .await
        .expect("the walk of the loop ends");
        assert!(
            matches!(
                harness.reads.moved_address(&off_chain_claim).await,
                Ok(None)
            ),
            "variant {variant}: a claim on a thing off the loop still answers"
        );
        let expected: std::collections::BTreeSet<_> = if variant % 2 == 0 {
            vec![alpha.clone()]
        } else {
            vec![alpha.clone(), beta.clone()]
        }
        .into_iter()
        .collect();
        assert!(
            matches!(&walked, Err(MemoryError::StoredDamage { what, things })
                if what.contains("lead back") && things.iter().cloned().collect::<std::collections::BTreeSet<_>>() == expected),
            "variant {variant}: the walk refuses: {walked:?}"
        );
        assert_eq!(
            harness
                .log()
                .read_from(Position(0), 1000)
                .await
                .expect("the log reads")
                .len(),
            before,
            "variant {variant} committed nothing"
        );
    }
}

/// **A creation, a metadata edit, an archive, a restore and a prose write each
/// leave the thing as the verbs of the log say.** The image is read back through
/// `Reads`, the way a served read is answered: name, aliases, archive state and the
/// exact prose the page keeps.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_entity_writers_leave_the_claims_state_agreeing_with_the_store() {
    let mut world = world("entity-events-writers").await;
    let writes = world
        .writes()
        .await
        .drawing(std::sync::Arc::new(|| "alpha001".to_string()));
    let reads = jojobot_domain::log::claims::Reads::new(
        world.writer.seam().expect("the ledgers are open"),
        std::sync::Arc::new(|| Ok::<(), jojobot_domain::memory::MemoryError>(())),
    );
    let homer = id("person:homer");
    let body = || {
        world
            .writer
            .seam()
            .expect("the ledgers are open")
            .read_claims(|state| state.object(&ObjectId("alpha001".into())).cloned())
    };
    let held = || async {
        reads
            .list_entities(None)
            .await
            .expect("the roster reads")
            .into_iter()
            .find(|entity| entity.id == homer)
            .expect("the thing is listed")
    };

    writes
        .add_entity(NewEntity::new(homer.clone(), "Homer", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    assert_eq!(
        body(),
        Some(jojobot_domain::log::claims::ObjectBody {
            kind: jojobot_domain::log::claims::KindId("person".into()),
            parent: None,
            name: "Homer".into(),
            source: "fixture".into(),
            aliases: vec![],
            boot: Some("on-demand".into()),
            metadata: std::collections::BTreeMap::from([("badge".into(), "alpha001".into())]),
            archived: false,
            bound_to: None,
        })
    );
    let created = held().await;
    assert_eq!(created.name, "Homer", "the creation is read back");
    assert!(created.aliases.is_empty(), "a creation names no alias");
    assert!(created.archived.is_none(), "a creation is not archived");

    let patch = EntityPatch {
        name: Some("Homer Simpson".into()),
        aliases: Some(vec!["Homie".into()]),
        ..EntityPatch::default()
    };
    writes
        .update_entity(&homer, patch)
        .await
        .expect("update")
        .written()
        .expect("not blocked");
    assert_eq!(
        body(),
        Some(jojobot_domain::log::claims::ObjectBody {
            kind: jojobot_domain::log::claims::KindId("person".into()),
            parent: None,
            name: "Homer Simpson".into(),
            source: "fixture".into(),
            aliases: vec!["Homie".into()],
            boot: Some("on-demand".into()),
            metadata: std::collections::BTreeMap::from([("badge".into(), "alpha001".into())]),
            archived: false,
            bound_to: None,
        })
    );
    let edited = held().await;
    assert_eq!(edited.name, "Homer Simpson", "the new name is read back");
    assert_eq!(edited.aliases, ["Homie"], "the aliases are read back");

    let before_archive = jiff::Timestamp::now();
    let archived = writes
        .archive_entity(&homer, "done", None)
        .await
        .expect("archive");
    let after_archive = jiff::Timestamp::now();
    let archived_at = archived
        .archived
        .as_ref()
        .expect("the archive has a timestamp")
        .at;
    assert!(archived_at >= before_archive && archived_at <= after_archive);
    assert_eq!(
        body(),
        Some(jojobot_domain::log::claims::ObjectBody {
            kind: jojobot_domain::log::claims::KindId("person".into()),
            parent: None,
            name: "Homer Simpson".into(),
            source: "fixture".into(),
            aliases: vec!["Homie".into()],
            boot: Some("on-demand".into()),
            metadata: std::collections::BTreeMap::from([
                ("badge".into(), "alpha001".into()),
                ("archived_reason".into(), "done".into()),
                ("archived_at".into(), archived_at.to_string()),
            ]),
            archived: true,
            bound_to: None,
        })
    );
    assert!(
        held().await.archived.is_some(),
        "the State holds the archive"
    );

    writes
        .restore_entity(&homer, None, None)
        .await
        .expect("restore");
    assert_eq!(
        body(),
        Some(jojobot_domain::log::claims::ObjectBody {
            kind: jojobot_domain::log::claims::KindId("person".into()),
            parent: None,
            name: "Homer Simpson".into(),
            source: "fixture".into(),
            aliases: vec!["Homie".into()],
            boot: Some("on-demand".into()),
            metadata: std::collections::BTreeMap::from([("badge".into(), "alpha001".into())]),
            archived: false,
            bound_to: None,
        })
    );
    let restored = held().await;
    assert!(restored.archived.is_none(), "the restore is read back");
    assert_eq!(restored.name, "Homer Simpson", "a restore keeps the name");
    assert_eq!(restored.aliases, ["Homie"], "a restore keeps the aliases");

    writes
        .set_prose(&homer, "Lives next door.", None)
        .await
        .expect("prose");
    assert_eq!(
        body(),
        Some(jojobot_domain::log::claims::ObjectBody {
            kind: jojobot_domain::log::claims::KindId("person".into()),
            parent: None,
            name: "Homer Simpson".into(),
            source: "fixture".into(),
            aliases: vec!["Homie".into()],
            boot: Some("on-demand".into()),
            metadata: std::collections::BTreeMap::from([
                ("badge".into(), "alpha001".into()),
                ("prose".into(), "Lives next door.".into()),
            ]),
            archived: false,
            bound_to: None,
        })
    );
    let page = reads
        .scan_entity(&homer)
        .await
        .expect("the page reads")
        .expect("the thing has a page");
    assert_eq!(page.prose, "Lives next door.", "the prose is kept exactly");
    assert_eq!(
        held().await.name,
        "Homer Simpson",
        "a prose write keeps the name"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A rename retires the old spelling and binds the new one**, and the object is
/// the same one under both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rename_moves_the_spelling_and_keeps_the_object() {
    let mut world = world("entity-events-rename").await;
    let (memory, from, to) = (
        world.writes().await,
        id("person:homer"),
        id("person:homer-simpson"),
    );
    {
        let (memory, new) = (
            memory.clone(),
            NewEntity::new(from.clone(), "Homer", "fixture"),
        );
        world
            .job(async move { memory.add_entity(new).await })
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    let key = world
        .writer
        .seam()
        .expect("the seam is open")
        .read_claims(|state| state.resolve("person:homer").cloned())
        .expect("the creation bound its spelling");
    let expected = world
        .writer
        .seam()
        .expect("the seam is open")
        .read_claims(|state| state.object(&key).cloned())
        .expect("the created object");
    {
        let (memory, from, to) = (memory.clone(), from.clone(), to.clone());
        world
            .job(async move {
                memory
                    .rename_entity(&from, &to, None, date(2026, 11, 5), Override::none(), None)
                    .await
            })
            .await
            .expect("rename")
            .written()
            .expect("not blocked");
    }
    assert_eq!(
        world
            .writer
            .seam()
            .expect("the seam is open")
            .read_claims(|state| state.object(&key).cloned()),
        Some(expected),
        "the renamed spelling keeps the complete object"
    );
    let seam = world.writer.seam().expect("the seam is open");
    assert_eq!(
        seam.read_claims(|state| state.resolve("person:homer-simpson").cloned()),
        Some(key),
        "the new spelling answers to the same object"
    );
    assert_eq!(
        seam.read_claims(|state| state.resolve("person:homer").cloned()),
        None,
        "the old spelling no longer answers"
    );
    // **The retirement carries the day the rename wrote to the former-handle
    // row**, read from the log's own member and from the row.
    let stored = "2026-11-05".to_string();
    let days: Vec<String> = world
        .writer
        .shared_log(&world.store)
        .read_from(jojobot_domain::log::Position(0), 100)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|member| crate::claims_log::codec::decode_own(&member).ok().flatten())
        .filter_map(|event| match event.payload {
            jojobot_domain::log::claims::ClaimEvent::AddressRetired { day, .. } => {
                Some(day.to_string())
            }
            _ => None,
        })
        .collect();
    assert_eq!(days, vec![stored], "the log holds the row's day");
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rename_checks_the_boot_measure_after_the_writer_takes_ownership() {
    use jojobot_domain::log::claims::{BootFloor, RenameInputs};
    use jojobot_domain::memory::MemoryError;
    let mut world = world("rename-inputs-writer").await;
    let memory = world.writes().await;
    world
        .job(async move {
            memory
                .add_entity(NewEntity::new(id("bot:alpha"), "Alpha", "fixture"))
                .await
                .unwrap()
                .written()
                .unwrap();
        })
        .await;
    let inputs = RenameInputs {
        boot: Some(BootFloor {
            after: jojobot_domain::text::BOOT_ANSWER.budget + 1,
            before: 1,
            parts: vec![("rules".into(), jojobot_domain::text::BOOT_ANSWER.budget + 1)],
            stamp_margin: 0,
        }),
        ..Default::default()
    };
    let memory = world.writes().await;
    let result = inputs
        .within(world.job(async move {
            memory
                .rename_entity(
                    &id("bot:alpha"),
                    &id("bot:beta"),
                    None,
                    date(2026, 11, 5),
                    Override::none(),
                    None,
                )
                .await
        }))
        .await;
    assert!(
        matches!(&result, Err(MemoryError::BootTooHeavy { subject, .. }) if subject == "bot:beta"),
        "the owned writer returned {result:?}"
    );
    let seam = world.writer.seam().expect("the seam is open");
    assert!(seam.read_claims(
        |state| state.resolve("bot:alpha").is_some() && state.resolve("bot:beta").is_none()
    ));
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A type declaration is an entity write too: it emits `TypeDeclared`, and only
/// when the declaration differs from the one the State holds.** The first
/// declaration and a changed one are events; declaring the same set again adds
/// none, so a boot that seeds the shipped types over a log that holds them leaves
/// the log as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_type_declaration_emits_only_when_it_differs_from_the_state() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

    let mut world = world("entity-events-declare").await;
    let declared = |keys: &[&str]| {
        DeclaredType::new(
            "pledge",
            keys.iter()
                .map(|key| Field::new(key, ValueType::Text))
                .collect(),
        )
    };
    let writes = world.writes().await;
    let declare = |keys: &'static [&'static str]| {
        let (memory, declaration) = (writes.clone(), declared(keys));
        world.job(async move { memory.declare_type(declaration, None).await })
    };
    declare(&["witness"]).await.expect("declared");
    declare(&["witness"]).await.expect("declared again");
    declare(&["witness", "date"]).await.expect("changed");

    let held = world
        .writer
        .seam()
        .expect("the seam is open")
        .read_claims(|state| state.declarations_of(&ObjectId("pledge".into())).to_vec());
    assert_eq!(
        held,
        vec![
            declared(&["witness"]).normalized(),
            declared(&["witness", "date"]).normalized()
        ],
        "one event for the first declaration, none for the repeat, one for the change"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A type the import already holds is declared again with no event.** The seam is
/// open before the import runs, as the startup passes leave it, so the State only
/// knows the import's type when the import has told the seam to read its batch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_type_the_import_holds_is_declared_again_with_no_event() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

    let mut world = world_over("entity-events-declare-imported", false).await;
    crate::testing::legacy_import_tables(&world.store)
        .await
        .expect("the recorded legacy tables");
    let declaration = DeclaredType::new("pledge", vec![Field::new("witness", ValueType::Text)]);
    let pool = crate::writer::sql::Pool::from(world.store.clone());
    {
        let (opener, pool) = (world.writer.clone(), pool.clone());
        world
            .writer
            .run(async move { opener.ensure_seam(&pool).await })
            .await
            .expect("the seam opens");
    }
    // The historical declaration predates the log and emits no event.
    sqlx::query(
        "INSERT INTO type_field (type_name, key_name, ordinal, holds, folds, origin, owner, required, one_of, must)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
        .bind(&declaration.name)
        .bind(&declaration.fields[0].key)
        .bind(1_i64)
        .bind(declaration.fields[0].holds_token())
        .bind(declaration.fields[0].folds.as_token())
        .bind(declaration.origin.as_token())
        .bind("type")
        .bind(declaration.fields[0].required)
        .bind(declaration.fields[0].one_of_cell())
        .bind(declaration.must.as_deref())
        .execute(&world.store)
        .await
        .expect("the historical declaration row is stored");
    let imported = crate::claims_import::import_claims_once(
        &world.writer,
        &world.store,
        &jojobot_domain::memory::owned::Provisions::default(),
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
    )
    .await
    .expect("the import runs");
    assert!(
        matches!(imported, crate::claims_import::Imported::Done { .. }),
        "the import ran and did not find an earlier one: {imported:?}"
    );
    let seam = world.writer.seam().expect("the seam is open");
    assert!(
        seam.read_claims(|state| state
            .declared_types()
            .iter()
            .any(|held| held.name == "pledge")),
        "the State holds the imported declaration before the repeat"
    );
    let (memory, again) = (world.writes().await, declaration.clone());
    world
        .job(async move { memory.declare_type(again, None).await })
        .await
        .expect("declared again through the served store");

    // Counted in the log itself: the State folds a repeated declaration into one.
    let declared: usize = world
        .writer
        .shared_log(&world.store)
        .read_from(jojobot_domain::log::Position(0), 100)
        .await
        .expect("the log reads")
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|member| crate::claims_log::codec::decode_own(&member).ok().flatten())
        .filter(|event| {
            matches!(
                &event.payload,
                jojobot_domain::log::claims::ClaimEvent::TypeDeclared { kind, .. }
                    if kind == &ObjectId("pledge".into())
            )
        })
        .count();
    assert_eq!(
        declared, 1,
        "the import's declaration stands alone: the repeat emitted nothing"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A stored row reads against the kinds the State of the job holds.** Inside a
/// writer job the State answers and the row reads; outside one the kinds this
/// process has seen declared answer, and a shipped kind is always among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_row_is_read_against_the_kinds_of_its_own_store() {
    let mut world = world_over("entity-events-row-kinds", false).await;
    crate::testing::legacy::seed_entity_rows(
        &world.store,
        NewEntity::new(id("thing:alpha"), "Alpha", "fixture"),
    )
    .await
    .expect("legacy entity rows");

    crate::testing::legacy::import_claims_now(&world.store).await;
    crate::testing::open_seam(&world.writer, &world.store).await;
    let reads = the_fold_over(&world).await.reads();
    let memory = reads.clone();
    let inside = world
        .job(async move { memory.list_entities(None).await })
        .await;
    let inside = inside.expect("the State's kinds read the row");
    assert_eq!(
        inside
            .iter()
            .map(|entity| (entity.id.0.as_str(), entity.name.as_str()))
            .collect::<Vec<_>>(),
        [("thing:alpha", "Alpha")],
        "the State's kinds read the row"
    );
    let outside = reads
        .list_entities(None)
        .await
        .expect("a shipped kind reads outside a job too");
    assert_eq!(
        outside
            .iter()
            .map(|entity| (entity.id.0.as_str(), entity.name.as_str()))
            .collect::<Vec<_>>(),
        [("thing:alpha", "Alpha")],
        "a shipped kind reads outside a job too"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A world holding a thing of a kind the store no longer declares** (rule 677: a
/// record's meaning is fixed when it is written). The kind is shipped by an earlier
/// build, a thing is stored under it, and the build then stops shipping it, so its
/// kind object is archived and the State's declared kinds leave it out. A read of the
/// thing decodes its handle and does not ask the declarations.
async fn a_world_with_an_archived_kind(name: &str) -> World {
    use jojobot_domain::memory::kinds;
    let world = world_over(name, false).await;
    let at = jiff::Timestamp::from_second(1_700_000_000).expect("a moment");
    kinds::intern_declared([ARCHIVED_KIND]);
    crate::testing::legacy::seed_entity_rows(
        &world.store,
        NewEntity::new(id(ARCHIVED_THING), "Alpha", "fixture"),
    )
    .await
    .expect("legacy entity rows");
    crate::testing::legacy::import_claims_now(&world.store).await;
    crate::testing::legacy::seed_kind_in_log(
        &world.store,
        ARCHIVED_KIND,
        jojobot_domain::memory::types::Origin::Shipped,
    )
    .await
    .expect("the earlier kind object");
    crate::testing::open_seam(&world.writer, &world.store).await;
    let seam = world.writer.seam().expect("the imported seam");
    // The build stops shipping it: the kind step archives the object.
    crate::claims_import::declare_the_kinds_once(&world.writer, &world.store, at)
        .await
        .expect("the kind step runs");
    assert!(
        !seam.read_claims(|state| state
            .declared_kinds()
            .iter()
            .any(|(token, _)| token == ARCHIVED_KIND)),
        "the kind is archived, so the State no longer declares it"
    );
    world
}

/// The old build supplies this kind while the fixture makes its links.
async fn a_world_before_kind_retirement(name: &str) -> World {
    let world = a_world_with_an_archived_kind(name).await;
    let seam = world.writer.seam().expect("the imported seam");
    let events = seam.read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(
            state,
            ARCHIVED_KIND,
            Some(jojobot_domain::memory::types::Origin::Shipped),
        )
    });
    world
        .job(async move {
            seam.submit(Vec::new(), events, jiff::Timestamp::now())
                .await
        })
        .await
        .expect("the earlier build supplies the kind");
    world
}

/// Retirement removes admission to the kind, never the records written under it.
async fn retire_the_fixture_kind(world: &World) {
    crate::claims_import::declare_the_kinds_once(
        &world.writer,
        &world.store,
        jiff::Timestamp::now(),
    )
    .await
    .expect("the build retires the kind");
    assert!(
        !world.writer.seam().expect("the seam").read_claims(|state| {
            state
                .declared_kinds()
                .iter()
                .any(|(kind, _)| kind == ARCHIVED_KIND)
        })
    );
}

const ARCHIVED_KIND: &str = "retired-walrus-two";
const ARCHIVED_THING: &str = "retired-walrus-two:alpha";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_row_of_an_archived_kind_still_reads() {
    let mut world = a_world_with_an_archived_kind("entity-events-row-archived-kind").await;
    let memory = the_fold_over(&world).await.reads();
    let read = world
        .job(async move { memory.list_entities(None).await })
        .await;
    assert!(
        read.as_ref()
            .is_ok_and(|rows| rows.iter().any(|row| row.id.as_str() == ARCHIVED_THING)),
        "a row of an archived kind reads: {read:?}"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn built_on_a_claim_of_an_archived_kind_still_reads() {
    let mut world = a_world_before_kind_retirement("entity-events-built-on-archived-kind").await;
    let writes = world.writes().await;
    let (source, derived) = world
        .job(async move {
            let source = writes
                .capture(jojobot_domain::memory::NewFact::about(
                    id(ARCHIVED_THING),
                    "the source claim",
                    date(2026, 9, 1),
                ))
                .await
                .expect("the source is captured")
                .written()
                .expect("not blocked")
                .address();
            writes
                .add_entity(NewEntity::new(id("person:homer"), "Homer", "fixture"))
                .await
                .expect("the holder is added")
                .written()
                .expect("not blocked");
            let mut derived = jojobot_domain::memory::NewFact::about(
                id("person:homer"),
                "derived from the former kind",
                date(2026, 9, 1),
            );
            derived.derived_from = Some(source.clone());
            let derived = writes
                .capture(derived)
                .await
                .expect("the derived claim is captured")
                .written()
                .expect("not blocked")
                .address();
            (source, derived)
        })
        .await;
    retire_the_fixture_kind(&world).await;
    let memory = the_fold_over(&world).await.reads();
    let asking = source.clone();
    let read = world
        .job(async move { memory.built_on(&asking).await })
        .await
        .expect("the archived-kind source reads");
    assert_eq!(
        read.iter().map(|fact| fact.address()).collect::<Vec<_>>(),
        [derived],
        "the archived-kind source keeps its derived claim"
    );
    assert_eq!(read[0].derived_from, Some(source));
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn referring_to_a_thing_of_an_archived_kind_still_reads() {
    let mut world = a_world_with_an_archived_kind("entity-events-referring-archived-kind").await;
    let seam = world.writer.seam().expect("the imported seam");
    let events = seam.read_claims(|state| {
        jojobot_domain::log::claims::import::kind_object_events(
            state,
            ARCHIVED_KIND,
            Some(jojobot_domain::memory::types::Origin::Shipped),
        )
    });
    world
        .job(async move {
            seam.submit(Vec::new(), events, jiff::Timestamp::now())
                .await
        })
        .await
        .expect("the earlier build still supplies the kind");
    let writes = world.writes().await;
    let pointing = id("person:homer");
    let target = id(ARCHIVED_THING);
    let claim = world
        .job(async move {
            writes
                .add_entity(NewEntity::new(pointing.clone(), "Homer", "fixture"))
                .await
                .expect("the referring thing is added")
                .written()
                .expect("not blocked");
            let mut claim = jojobot_domain::memory::NewFact::about(
                pointing,
                "points at the retired kind",
                date(2026, 9, 1),
            );
            claim.fields.insert("points_at".into(), target.to_string());
            writes
                .capture(claim)
                .await
                .expect("the reference is captured")
                .written()
                .expect("not blocked")
        })
        .await;
    assert_eq!(
        claim.field_handles(),
        [id(ARCHIVED_THING)],
        "the fixture captured a field link before retirement"
    );
    // The pointer was made while its kind was known; retiring the kind must
    // leave that stored pointer readable.
    crate::claims_import::declare_the_kinds_once(
        &world.writer,
        &world.store,
        jiff::Timestamp::from_second(1_700_000_000).expect("a moment"),
    )
    .await
    .expect("the build retires the kind");
    assert!(
        !world.writer.seam().expect("the seam").read_claims(|state| {
            state
                .declared_kinds()
                .iter()
                .any(|(kind, _)| kind == ARCHIVED_KIND)
        })
    );
    let memory = the_fold_over(&world).await.reads();
    let read = world
        .job(async move { memory.referring_to(&id(ARCHIVED_THING)).await })
        .await;
    let referring = read.expect("a reference to an archived kind reads");
    assert_eq!(
        referring
            .iter()
            .map(|fact| fact.address())
            .collect::<Vec<_>>(),
        [claim.address()],
        "the archived-kind target keeps its incoming claim"
    );
    assert_eq!(
        referring[0].fields.get("points_at").map(String::as_str),
        Some(ARCHIVED_THING)
    );
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_thought_writers_of_a_thing_of_an_archived_kind_still_read() {
    let mut world = a_world_before_kind_retirement("entity-events-writers-archived-kind").await;
    let writes = world.writes().await;
    world
        .job(async move {
            writes
                .add_entity(NewEntity::new(id("bot:sigma"), "Sigma", "fixture"))
                .await
                .expect("the writing bot is added")
                .written()
                .expect("not blocked");
            let mut thought = jojobot_domain::memory::NewFact::about(
                id("bot:sigma"),
                "a thought on the former kind",
                date(2026, 9, 1),
            );
            thought.edge = Some(jojobot_domain::memory::Edge::new(
                jojobot_domain::memory::EdgeShape::Connection,
                id(ARCHIVED_THING),
            ));
            writes
                .capture(thought)
                .await
                .expect("the bot writes its thought")
                .written()
                .expect("not blocked");
        })
        .await;
    retire_the_fixture_kind(&world).await;
    let memory = the_fold_over(&world).await.reads();
    let read = world
        .job(async move { memory.thought_writers(&id(ARCHIVED_THING)).await })
        .await
        .expect("the archived-kind target's writers read");
    assert_eq!(
        read,
        [id("bot:sigma")],
        "the archived-kind target keeps the bot that wrote into it"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **The adapter refuses a reference to a kind its store does not declare**, with no
/// verb in front of it: a kind only another store of this process declared parses, and
/// the declaration is still refused before it is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_adapter_refuses_a_reference_to_a_kind_its_store_does_not_declare() {
    use jojobot_domain::memory::types::{DeclaredType, Field};
    let mut world = world("entity-events-declare-foreign-kind").await;
    jojobot_domain::memory::kinds::intern_declared(["retired-walrus-seven"]);
    let kind = jojobot_domain::memory::EntityKind::from_token("retired-walrus-seven")
        .expect("another store declared the kind, so the process parses it");
    let memory = world.writes().await;
    let refused = world
        .job(async move {
            memory
                .declare_type(
                    DeclaredType::new("stray", vec![Field::pointing_at("venue", kind)]),
                    None,
                )
                .await
        })
        .await;
    let said = refused
        .expect_err("a kind this store does not declare is refused")
        .to_string();
    assert!(
        said.contains("retired-walrus-seven"),
        "the refusal names the kind: {said}"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **The fold over the world, with its image loaded**: the State it reads holds the
/// archived kind's object, and the fold answers a read from it before the store.
async fn the_fold_over(world: &World) -> crate::fold::Folded {
    // The world's own writer holds the seam, so the fold shares it.
    let folded = crate::fold::Folded::new(std::sync::Arc::new(world.memory.clone()))
        .with_writer(world.writer.clone());
    folded.rebuild().await.expect("the fold loads");
    folded
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fold_reads_what_was_built_on_a_claim_of_an_archived_kind() {
    let mut world = a_world_before_kind_retirement("entity-events-fold-built-on").await;
    let writes = world.writes().await;
    let (source, derived) = world
        .job(async move {
            let source = writes
                .capture(jojobot_domain::memory::NewFact::about(
                    id(ARCHIVED_THING),
                    "the source claim",
                    date(2026, 9, 1),
                ))
                .await
                .expect("the source is captured")
                .written()
                .expect("not blocked")
                .address();
            writes
                .add_entity(NewEntity::new(id("person:homer"), "Homer", "fixture"))
                .await
                .expect("the holder is added")
                .written()
                .expect("not blocked");
            let mut derived = jojobot_domain::memory::NewFact::about(
                id("person:homer"),
                "derived from the former kind",
                date(2026, 9, 1),
            );
            derived.derived_from = Some(source.clone());
            let derived = writes
                .capture(derived)
                .await
                .expect("the derived claim is captured")
                .written()
                .expect("not blocked")
                .address();
            (source, derived)
        })
        .await;
    retire_the_fixture_kind(&world).await;
    let folded = the_fold_over(&world).await;
    let read = folded
        .reads()
        .built_on(&source)
        .await
        .expect("the fold reads the archived-kind source");
    assert_eq!(
        read.iter().map(|fact| fact.address()).collect::<Vec<_>>(),
        [derived],
        "the fold keeps the claim derived from the archived kind"
    );
    assert_eq!(read[0].derived_from, Some(source));
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fold_reads_who_points_at_a_thing_of_an_archived_kind() {
    let mut world = a_world_before_kind_retirement("entity-events-fold-referring").await;
    let writes = world.writes().await;
    let claim = world
        .job(async move {
            writes
                .add_entity(NewEntity::new(id("person:homer"), "Homer", "fixture"))
                .await
                .expect("the referring holder is added")
                .written()
                .expect("not blocked");
            let mut claim = jojobot_domain::memory::NewFact::about(
                id("person:homer"),
                "points at the former kind",
                date(2026, 9, 1),
            );
            claim
                .fields
                .insert("points_at".into(), ARCHIVED_THING.into());
            writes
                .capture(claim)
                .await
                .expect("the field link is captured")
                .written()
                .expect("not blocked")
        })
        .await;
    assert_eq!(claim.field_handles(), [id(ARCHIVED_THING)]);
    retire_the_fixture_kind(&world).await;
    let folded = the_fold_over(&world).await;
    let read = folded
        .reads()
        .referring_to(&id(ARCHIVED_THING))
        .await
        .expect("the fold reads the archived-kind field target");
    assert_eq!(
        read.iter().map(|fact| fact.address()).collect::<Vec<_>>(),
        [claim.address()],
        "the fold keeps the archived-kind target's incoming claim"
    );
    assert_eq!(
        read[0].fields.get("points_at").map(String::as_str),
        Some(ARCHIVED_THING)
    );
    world.writer.drain().await;
    world.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fold_reads_the_thought_writers_of_a_thing_of_an_archived_kind() {
    let mut world = a_world_before_kind_retirement("entity-events-fold-writers").await;
    let writes = world.writes().await;
    world
        .job(async move {
            writes
                .add_entity(NewEntity::new(id("bot:sigma"), "Sigma", "fixture"))
                .await
                .expect("the writing bot is added")
                .written()
                .expect("not blocked");
            let mut thought = jojobot_domain::memory::NewFact::about(
                id("bot:sigma"),
                "a thought on the former kind",
                date(2026, 9, 1),
            );
            thought.edge = Some(jojobot_domain::memory::Edge::new(
                jojobot_domain::memory::EdgeShape::Connection,
                id(ARCHIVED_THING),
            ));
            writes
                .capture(thought)
                .await
                .expect("the bot writes its thought")
                .written()
                .expect("not blocked");
        })
        .await;
    retire_the_fixture_kind(&world).await;
    let folded = the_fold_over(&world).await;
    let read = folded
        .reads()
        .thought_writers(&id(ARCHIVED_THING))
        .await
        .expect("the fold reads the archived-kind target's writers");
    assert_eq!(
        read,
        [id("bot:sigma")],
        "the fold keeps the archived-kind target's writing bot"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A legacy entity fixture emits nothing**: importing the rows remains the
/// act that puts a preexisting entity in the log.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn legacy_entity_rows_are_written_without_claims_events() {
    let mut world = world("entity-events-bare-commits").await;
    let handle = id("person:homer");
    let held = || async {
        world
            .writer
            .shared_log(&world.store)
            .read_from(jojobot_domain::log::Position(1), 1000)
            .await
            .expect("the log reads")
            .iter()
            .map(|batch| batch.members().len())
            .sum::<usize>()
    };
    let before = held().await;
    crate::testing::legacy::seed_entity_rows(
        &world.store,
        NewEntity::new(handle.clone(), "Homer", "fixture"),
    )
    .await
    .expect("legacy entity rows");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entity WHERE id = ?")
        .bind(handle.as_str())
        .fetch_one(&world.store)
        .await
        .expect("the count reads");
    assert_eq!(rows, 1, "the legacy fixture did not commit");
    assert_eq!(
        held().await,
        before,
        "the legacy fixture put something in the log"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A write made after a merge, through the verbs, leaves what the State holds of each
/// thing what a fold of its writes makes**: a claim written under the folded handle, a
/// claim the merge moved revised under the address it had, and a claim written on the
/// survivor. A thing's newest change is always a moment its own writes make.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_after_a_merge_leaves_the_held_fields_what_a_fold_makes() {
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{FactPatch, NewFact};
    use std::collections::BTreeMap;

    let mut world = world("folded-write-newest").await;
    crate::testing::open_seam(&world.writer, &world.store).await;
    let memory = jojobot_domain::log::claims::Writes::over_log(
        world.writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(world.writer.serial());
    let (memory, alpha, beta) = (memory, id("person:alpha"), id("person:beta"));
    for handle in [&alpha, &beta] {
        let (memory, new) = (
            memory.clone(),
            NewEntity::new(handle.clone(), handle.as_str(), "fixture"),
        );
        world
            .job(async move { memory.add_entity(new).await })
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    let mood = |handle: &EntityId, claim: &str, value: &str, day: i8| {
        state(NewFact {
            fields: BTreeMap::from([("mood".to_string(), value.to_string())]),
            ..NewFact::about(handle.clone(), claim, date(2026, 9, day))
        })
    };
    let check = |world: &World, after: &str| {
        let seam = world.writer.seam().expect("the seam opened");
        if let Err(differs) = seam.read_claims(|state| state.held_fields_are_what_a_fold_makes()) {
            panic!("after {after}: {differs}");
        }
    };
    let mut written = Vec::new();
    for (handle, claim, value, day) in [
        (&alpha, "alpha is calm", "calm", 1),
        (&beta, "beta is tense", "tense", 2),
    ] {
        let (memory, fact) = (memory.clone(), mood(handle, claim, value, day));
        written.push(
            world
                .job(async move { memory.capture(fact).await })
                .await
                .expect("capture")
                .written()
                .expect("not blocked"),
        );
    }
    check(&world, "the captures");
    // **What the State holds of the survivor's `mood`**, so a write that never reached the
    // State shows: the state is read for the value, the stream and the newest moment.
    let mood_of_alpha = |world: &World| {
        let seam = world.writer.seam().expect("the seam opened");
        seam.read_claims(|state| {
            let object = state
                .resolve(alpha.as_str())
                .cloned()
                .expect("alpha is held");
            let declared = state.declared_types_shared();
            (
                state.fields(&object, &declared).get("mood").cloned(),
                state
                    .key_trails(&object)
                    .history
                    .get("mood")
                    .map_or(0, Vec::len),
                state.newest_change(&object),
            )
        })
    };
    let (_, writes_before_merge, _) = mood_of_alpha(&world);
    assert_eq!(writes_before_merge, 1, "alpha wrote one mood");

    {
        let (memory, beta, alpha) = (memory.clone(), beta.clone(), alpha.clone());
        world
            .job(async move {
                memory
                    .merge(
                        &beta,
                        &alpha,
                        Some("filed twice"),
                        date(2026, 9, 3),
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                        Some("run-a"),
                    )
                    .await
            })
            .await
            .expect("the merge lands");
    }
    check(&world, "the merge");
    let (held_mood, writes_after_merge, newest_after_merge) = mood_of_alpha(&world);
    assert_eq!(
        writes_after_merge, 2,
        "the folded thing's mood joined alpha's stream"
    );
    assert_eq!(
        held_mood.as_deref(),
        Some("tense"),
        "the folded write is the newer"
    );

    // A claim written under the handle that was folded away.
    let late = {
        let (memory, fact) = (memory.clone(), mood(&beta, "beta late", "late", 4));
        world.job(async move { memory.capture(fact).await }).await
    };
    assert!(
        matches!(late, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "a write under the folded handle lands: {late:?}"
    );
    check(&world, "a write to the folded handle");
    let (held_mood, writes, newest) = mood_of_alpha(&world);
    assert_eq!(
        writes, 3,
        "the write under the folded handle is in alpha's stream"
    );
    assert_eq!(
        held_mood.as_deref(),
        Some("late"),
        "alpha holds the late mood"
    );
    assert!(
        newest > newest_after_merge,
        "the write moved alpha's newest change"
    );

    // The claim the merge moved, revised under the address it had before the merge.
    let moved = written[1].address();
    let revised = {
        let (memory, moved) = (memory.clone(), moved.clone());
        world
            .job(async move {
                memory
                    .update_fact(
                        &moved,
                        FactPatch {
                            fields: BTreeMap::from([("mood".to_string(), "cross".to_string())]),
                            sets: ["mood".to_string()].into(),
                            ..FactPatch::default()
                        },
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                    )
                    .await
            })
            .await
    };
    assert!(
        matches!(revised, Ok(jojobot_domain::memory::Guarded::Written(_))),
        "a revision of the moved claim under its old address lands: {revised:?}"
    );
    check(&world, "a revision of the moved claim");
    let (held_mood, writes, _) = mood_of_alpha(&world);
    assert_eq!(writes, 4, "the revision is a write of alpha's stream");
    assert_eq!(
        held_mood.as_deref(),
        Some("cross"),
        "alpha holds the revised mood"
    );

    // A claim written on the survivor.
    {
        let (memory, fact) = (memory.clone(), mood(&alpha, "alpha again", "steady", 5));
        world
            .job(async move { memory.capture(fact).await })
            .await
            .expect("capture")
            .written()
            .expect("not blocked");
    }
    check(&world, "a write on the survivor");
    let (held_mood, writes, _) = mood_of_alpha(&world);
    assert_eq!(writes, 5, "the survivor's own write is in its stream");
    assert_eq!(
        held_mood.as_deref(),
        Some("steady"),
        "alpha holds its latest mood"
    );
    world.writer.drain().await;
    world.server.stop().await;
}

/// **A claim revised after its thing was folded into another sixty-five times lands under the
/// last survivor.** The emitter followed at most sixty-four merges and stopped at the
/// sixty-fifth thing, so the write named a thing that was itself folded away; the State put the
/// stream under that name and counted the moment on the survivor, and what it held was not what
/// a fold of the writes makes. A chain of merges has no length limit, and the walk has none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_revised_after_sixty_five_merges_lands_under_the_last_survivor() {
    use jojobot_domain::memory::testing::contract::state;
    use jojobot_domain::memory::{FactPatch, Guarded, NewFact};
    use std::collections::BTreeMap;

    const MERGES: usize = 65;
    let mut world = world("folded-write-chain").await;
    crate::testing::open_seam(&world.writer, &world.store).await;
    let memory = jojobot_domain::log::claims::Writes::over_log(
        world.writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(world.writer.serial());
    let letters = |n: usize| {
        format!(
            "{}{}",
            (b'a' + (n / 26) as u8) as char,
            (b'a' + (n % 26) as u8) as char
        )
    };
    let things: Vec<EntityId> = (0..=MERGES)
        .map(|n| id(&format!("person:{}", letters(n))))
        .collect();
    for (n, handle) in things.iter().enumerate() {
        let (memory, mut new) = (
            memory.clone(),
            NewEntity::new(handle.clone(), letters(n), "fixture"),
        );
        let first = {
            let (memory, new) = (memory.clone(), new.clone());
            world.job(async move { memory.add_entity(new).await }).await
        };
        match first.expect("add") {
            Guarded::Written(_) => {}
            Guarded::Blocked {
                attempted,
                candidates,
            } => {
                new.override_token = Some(jojobot_domain::memory::guard::override_token(
                    &attempted,
                    &candidates,
                ));
                new.override_reason = Some("a different thing".into());
                world
                    .job(async move { memory.add_entity(new).await })
                    .await
                    .expect("add")
                    .written()
                    .expect("the override lifts the refusal");
            }
        }
    }
    // The object the first thing is filed under, read before any merge folds it away.
    let first_key = world
        .writer
        .seam()
        .expect("the seam opened")
        .read_claims(|state| state.resolve(things[0].as_str()).cloned())
        .expect("the State holds the first thing")
        .0;
    let held = {
        let (memory, fact) = (
            memory.clone(),
            state(NewFact {
                fields: BTreeMap::from([("mood".to_string(), "calm".to_string())]),
                ..NewFact::about(things[0].clone(), "calm at first", date(2026, 9, 1))
            }),
        );
        world
            .job(async move { memory.capture(fact).await })
            .await
            .expect("capture")
            .written()
            .expect("not blocked")
            .address()
    };
    for pair in things.windows(2) {
        let (memory, folded, survivor) = (memory.clone(), pair[0].clone(), pair[1].clone());
        world
            .job(async move {
                memory
                    .merge(
                        &folded,
                        &survivor,
                        Some("one more"),
                        date(2026, 9, 3),
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                        Some("run-a"),
                    )
                    .await
            })
            .await
            .expect("the merge lands");
    }
    let revised = {
        let memory = memory.clone();
        world
            .job(async move {
                memory
                    .update_fact(
                        &held,
                        FactPatch {
                            fields: BTreeMap::from([("mood".to_string(), "cross".to_string())]),
                            sets: ["mood".to_string()].into(),
                            ..FactPatch::default()
                        },
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                    )
                    .await
            })
            .await
    };
    let Ok(Guarded::Written(revised)) = revised else {
        panic!("the revision lands: {revised:?}");
    };
    // **The claim the State holds is served from the last survivor, under the label the
    // revision names**: the walk of where a claim is served follows the chain of merges to its
    // end, and the revision's claim body carries what it found. A walk that stopped early
    // names a thing that was itself folded away.
    let seam = world.writer.seam().expect("the seam opened");
    let badge_of = |handle: EntityId| {
        seam.read_claims(|state| state.resolve(handle.as_str()).cloned())
            .expect("the State holds the thing")
            .0
    };
    let last_key = badge_of(things[MERGES].clone());
    let held_claim = seam.read_claims(|state| {
        let record = state.record_at_origin(&jojobot_domain::log::ObjectId(first_key), "f1")?;
        state
            .record(&record)
            .map(|held| (held.claim.home.clone(), held.claim.label.clone()))
    });
    assert_eq!(
        held_claim,
        Some((
            jojobot_domain::log::ObjectId(last_key),
            revised.id.as_str().to_string()
        )),
        "the revised claim is served from the last survivor under the label it names"
    );
    if let Err(differs) = seam.read_claims(|state| state.held_fields_are_what_a_fold_makes()) {
        panic!("after a revision past {MERGES} merges: {differs}");
    }
    let last = things[MERGES].clone();
    let mood = seam.read_claims(|state| {
        let object = state.resolve(last.as_str()).cloned()?;
        state
            .fields(&object, &state.declared_types_shared())
            .get("mood")
            .cloned()
    });
    assert_eq!(
        mood.as_deref(),
        Some("cross"),
        "the survivor holds the revised mood"
    );
    world.writer.drain().await;
    world.server.stop().await;
}
