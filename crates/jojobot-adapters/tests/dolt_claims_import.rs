//! Supply reconciliation and operator overlays over the real log store.

use std::sync::Arc;

use jiff::{Timestamp, civil::date};
use jojobot_adapters::claims_import::{ClaimsImportError, Imported, begin_a_fresh_log};
use jojobot_adapters::claims_log::codec;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{open_seam, shared_database};
use jojobot_adapters::writer::Writer;
use jojobot_domain::log::Event;
use jojobot_domain::log::claims::{ClaimEvent, State};

use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{Entity, EntityId, EntityKind, NewEntity};

/// **A writer whose seam holds the log the import filled**: the reconcile plans over
/// the State the seam holds and commits through it, and a writer with no seam has none.
async fn seamed(pool: &sqlx::MySqlPool) -> Writer {
    let writer = Writer::default();
    open_seam(&writer, pool).await;
    writer
}

/// A migrated store of this case's own, with the shipped kinds.
async fn store(label: &str) -> sqlx::MySqlPool {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    pool
}

/// Every claims event the log holds, in order, as stored.
async fn logged(pool: &sqlx::MySqlPool) -> Vec<Event<ClaimEvent>> {
    // Read with plain SQL: opening a second writer on the pool for every read
    // would hold a connection each.
    let payloads: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the log is readable");
    let mut events = Vec::new();
    for payload in payloads {
        for bytes in jojobot_adapters::testing::stored_members(&payload) {
            if let Some(event) = codec::decode_own(&bytes).expect("every stored event reads") {
                events.push(event);
            }
        }
    }
    events
}

/// The names a list of declarations carries: what a build ships, for a list that
/// is also the build's whole shipped set.
fn names_of(list: &[jojobot_domain::memory::types::DeclaredType]) -> Vec<String> {
    list.iter()
        .map(|declaration| declaration.name.clone())
        .collect()
}

/// The run's own day. `at()` is 08:00 UTC on the 15th of January 2027, so the day
/// before it is one no UTC reading of that clock gives.
fn the_day() -> jiff::civil::Date {
    date(2027, 1, 14)
}

fn at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).expect("a moment")
}

/// A record the build supplies, as the boot hands it to the import.
fn supplied_view(handle: &str) -> Provisions {
    Provisions::new(vec![Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: EntityId(handle.to_string()),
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
        std::collections::BTreeMap::new(),
    )])
}

/// Several records the build supplies, as the boot hands them over.
fn supplied_views(handles: &[&str]) -> Provisions {
    Provisions::new(
        handles
            .iter()
            .map(|handle| {
                Provision::record(
                    Entity {
                        folded_names: Vec::new(),
                        id: EntityId((*handle).to_string()),
                        kind: EntityKind::VIEW,
                        name: "A view".into(),
                        aliases: Vec::new(),
                        source: "jojobot".into(),
                        crm: None,
                        parent: None,
                        boot: Default::default(),
                        merged_into: None,
                        badge: None,
                        archived: None,
                    },
                    std::collections::BTreeMap::new(),
                )
            })
            .collect(),
    )
}

/// **A later boot binds only what the supply list added, and an unchanged list
/// appends nothing.** The import made the record the first build supplied. A build
/// that supplies one more appends exactly that record's creation and binding in
/// one batch; the same list again appends no batch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_appends_the_new_record_and_then_nothing() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    let pool = store("claims-reconcile").await;
    let first = supplied_views(&["view:loops"]);
    begin_a_fresh_log(&Writer::default(), &pool, &first, at())
        .await
        .expect("the import runs");
    let batches = |pool: sqlx::MySqlPool| async move {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM event_log WHERE first_position IS NOT NULL",
        )
        .fetch_one(&pool)
        .await
        .expect("the batches count")
    };
    let after_import = batches(pool.clone()).await;
    // The import takes the supplied records from the same reconcile: the identity, the
    // binding, the page and the defaults are in the log, so the first reconcile adds nothing.
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &first,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the import already holds the build's values"
    );
    let after_values = batches(pool.clone()).await;
    assert_eq!(after_values, after_import, "no batch");
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &first,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the list the log holds appends nothing"
    );
    assert_eq!(batches(pool.clone()).await, after_values);

    let later = supplied_views(&["view:loops", "view:board"]);
    assert!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &later,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs")
            >= 2,
        "the new record's creation and binding, and its values"
    );
    assert_eq!(
        batches(pool.clone()).await,
        after_values + 1,
        "in one batch"
    );
    assert_eq!(
        reconcile_supply_list_once(
            &seamed(&pool).await,
            &pool,
            &later,
            &[],
            &[],
            at(),
            the_day()
        )
        .await
        .expect("reconcile runs"),
        0,
        "the same list again appends nothing"
    );
    assert_eq!(batches(pool.clone()).await, after_values + 1);
    let state = State::replay(logged(&pool).await.iter());
    assert_eq!(
        state.resolve("view:board"),
        Some(&jojobot_domain::log::claims::import::supply_identity(
            "view:board"
        ))
    );
}

/// **A renamed record keeps its identity through a real store, and two records
/// cannot share a first handle.** The first build supplies `view:loops`; a later
/// one supplies the same record as `view:board`, naming its first handle. One
/// reconcile moves the address on the same identity. Two records naming one first
/// handle are refused before anything is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_moves_a_renamed_record_and_refuses_two_with_one_first_handle() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    let pool = store("claims-reconcile-rename").await;
    begin_a_fresh_log(
        &Writer::default(),
        &pool,
        &supplied_views(&["view:loops"]),
        at(),
    )
    .await
    .expect("the import runs");

    let renamed = Provisions::new(
        supplied_views(&["view:board"])
            .records()
            .map(|(entity, fields)| {
                Provision::record(entity.clone(), fields.clone()).first_supplied_as("view:loops")
            })
            .collect(),
    );
    reconcile_supply_list_once(
        &seamed(&pool).await,
        &pool,
        &renamed,
        &[],
        &[],
        at(),
        the_day(),
    )
    .await
    .expect("the rename reconciles");
    let retired_on: Vec<_> = logged(&pool)
        .await
        .iter()
        .filter_map(|event| match &event.payload {
            ClaimEvent::AddressRetired { address, day, .. } if address == "view:loops" => {
                Some(*day)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        retired_on,
        vec![the_day()],
        "the rename retires the old spelling on the run's day, not on the clock's UTC day"
    );
    let state = State::replay(logged(&pool).await.iter());
    let identity = jojobot_domain::log::claims::import::supply_identity("view:loops");
    assert_eq!(state.resolve("view:board"), Some(&identity));
    assert_eq!(state.resolve("view:loops"), None);

    let twice = Provisions::new(
        ["view:board", "view:upgrade-fixture-view"]
            .iter()
            .flat_map(|handle| {
                supplied_views(&[handle])
                    .records()
                    .map(|(entity, fields)| {
                        Provision::record(entity.clone(), fields.clone())
                            .first_supplied_as("view:loops")
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
    );
    let refused = reconcile_supply_list_once(
        &seamed(&pool).await,
        &pool,
        &twice,
        &[],
        &[],
        at(),
        the_day(),
    )
    .await
    .expect_err("two records with one first handle are refused");
    assert!(
        matches!(&refused, ClaimsImportError::Unmappable(why) if why.contains("first supplied under")),
        "{refused:?}"
    );
}

/// **A release that changes a shipped kind reaches the State.** The import does
/// not declare kinds; the reconcile does, the first time and when a build changes
/// one. An earlier build's list declared `person` with another key. The build now
/// ships it as `seed` writes it today: one reconcile appends only that kind's new
/// declaration, the State's kind equals the build's, the import's marker stays
/// before it, and the same list appends nothing the second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_declares_a_shipped_kind_the_build_changed() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-kinds").await;
    begin_a_fresh_log(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let build = jojobot_domain::memory::kinds::shipped_declarations();
    // The list an earlier build declared: the same kinds, `person` with another key.
    let earlier: Vec<DeclaredType> = build
        .iter()
        .map(|declaration| {
            if declaration.name == "person" {
                DeclaredType::shipped("person", vec![Field::new("an_old_key", ValueType::Text)])
            } else {
                declaration.clone()
            }
        })
        .collect();
    let run = |list: Vec<DeclaredType>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &list,
                &names_of(&list),
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    assert_eq!(
        jojobot_adapters::claims_import::declare_the_kinds_once(&seamed(&pool).await, &pool, at())
            .await
            .expect("the kinds are declared"),
        build.len(),
        "the kind step makes the kind object of every shipped kind"
    );
    assert_eq!(
        run(earlier.clone()).await,
        build.len(),
        "the first boot declares every shipped kind"
    );
    assert_eq!(run(earlier).await, 0, "the same list appends nothing");
    assert_eq!(
        run(build.clone()).await,
        1,
        "only the kind the build changed is declared again"
    );
    let held = logged(&pool).await;
    let state = State::replay(held.iter());
    let person = build
        .iter()
        .find(|declaration| declaration.name == "person")
        .expect("person is shipped");
    assert_eq!(
        state.declared(&jojobot_domain::log::ObjectId("person".into())),
        Some(person),
        "the State's kind is the build's"
    );
    let ended = held
        .iter()
        .position(|event| matches!(event.payload, ClaimEvent::ImportCompleted { .. }))
        .expect("the import ended");
    let declared = held
        .iter()
        .rposition(
            |event| matches!(&event.payload, ClaimEvent::TypeDeclared { kind, .. } if kind.0 == "person"),
        )
        .expect("the kind is declared");
    assert!(
        ended < declared,
        "the import's marker stays before the new declaration"
    );
    assert_eq!(
        run(build).await,
        0,
        "the build's list appends nothing again"
    );
}

/// **A kind a later build stops shipping is taken back, and only that kind.** An
/// earlier build shipped `dobro` and `person`; the build now ships neither. The
/// reconcile withdraws `dobro`, whose kind no object wears, and keeps `person`,
/// which Homer wears (a kind with an object is never left undeclared), and keeps
/// `sketch`, a type a caller declared and no build ships. A second run appends
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_withdraws_a_shipped_kind_the_build_stopped_shipping() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-removed-kind").await;
    {
        let world = jojobot_adapters::testing::TestStore::open(&pool).await;
        world
            .writes
            .add_entity(NewEntity::new(
                EntityId("person:homer".into()),
                "Homer",
                "fixture",
            ))
            .await
            .expect("the entity is written")
            .written()
            .expect("admitted");
        world
            .writes
            .declare_type(
                DeclaredType::new("sketch", vec![Field::new("mood", ValueType::Text)]),
                None,
            )
            .await
            .expect("the caller's type is declared");
        world.writer().drain().await;
    }
    let dobro = DeclaredType::shipped("dobro", vec![Field::new("strings", ValueType::Text)]);
    let earlier: Vec<DeclaredType> = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain([dobro])
        .collect();
    let now: Vec<DeclaredType> = earlier
        .iter()
        .filter(|declaration| declaration.name != "dobro" && declaration.name != "person")
        .cloned()
        .collect();
    let run = |list: Vec<DeclaredType>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &list,
                &names_of(&list),
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    run(earlier).await;
    let withdrawn = run(now.clone()).await;
    assert_eq!(withdrawn, 1, "the kind nothing wears is withdrawn");
    let state = State::replay(logged(&pool).await.iter());
    assert_eq!(
        state.declared(&ObjectId("dobro".into())),
        None,
        "the kind the build dropped is no longer declared"
    );
    assert!(
        state.declared(&ObjectId("person".into())).is_some(),
        "a kind an object wears stays declared"
    );
    assert!(
        state.declared(&ObjectId("sketch".into())).is_some(),
        "a caller's declaration is never the build's to take back"
    );
    assert_eq!(run(now).await, 0, "a second run appends nothing");
}

/// **A name the build ships is not withdrawn because the list compared leaves it
/// out.** The reconcile is handed the declarations to compare and, apart from them,
/// every name the build ships. A shipped kind missing from the compared list stays
/// declared; the same kind missing from the shipped names goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_reconcile_keeps_a_shipped_name_the_compared_list_leaves_out() {
    use jojobot_adapters::claims_import::reconcile_supply_list_once;
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    let pool = store("claims-reconcile-ships-apart").await;
    begin_a_fresh_log(&Writer::default(), &pool, &Provisions::default(), at())
        .await
        .expect("the import runs");
    let dobro = DeclaredType::shipped("dobro", vec![Field::new("strings", ValueType::Text)]);
    let list = vec![dobro];
    let run = |compared: Vec<DeclaredType>, ships: Vec<String>| {
        let pool = pool.clone();
        async move {
            reconcile_supply_list_once(
                &seamed(&pool).await,
                &pool,
                &Provisions::default(),
                &compared,
                &ships,
                at(),
                the_day(),
            )
            .await
            .expect("reconcile runs")
        }
    };
    run(list.clone(), names_of(&list)).await;
    let kept = run(Vec::new(), names_of(&list)).await;
    assert_eq!(kept, 0, "the build ships it, so nothing is withdrawn");
    let state = State::replay(logged(&pool).await.iter());
    assert!(
        state.declared(&ObjectId("dobro".into())).is_some(),
        "the declaration stays"
    );
    assert_eq!(
        run(Vec::new(), Vec::new()).await,
        1,
        "a name the build does not ship goes"
    );
}

/// **A relist after an unrelated write keeps the operator's name on a record the
/// build supplies, over the real store.** The import binds the record in the log,
/// so the claims State lists it under the build's name; the relist the next write
/// makes has to put the operator's name and aliases back over that row.
///
/// **The import's Writer is dropped after it drains.** A Writer that lives on holds
/// the log's single-writer lock, and the journaled store the case then writes
/// through waits for it and gives up.
///
/// **The search assertions are controls and carry none of the proof**: the
/// operator's own update refreshes the record in the index, and the unrelated add
/// re-indexes only the entity it names, so they hold with the fix removed. The
/// listing assertion after the unrelated write is the one the fix moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relist_after_an_unrelated_write_keeps_the_operators_name_on_a_supplied_record_in_the_real_store()
 {
    use jojobot_adapters::search::{IndexedMemory, Retrieval};
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::memory::EntityPatch;
    use jojobot_domain::memory::search::{Hit, Search, SearchQuery};

    let pool = store("claims-import-relist-supplied-name").await;
    let supplied = supplied_view("view:loops");
    let view = EntityId("view:loops".to_string());
    {
        let writer = Writer::default();
        let imported = begin_a_fresh_log(&writer, &pool, &supplied, at())
            .await
            .expect("the import runs");
        assert!(matches!(imported, Imported::Done { .. }), "{imported:?}");
        writer.drain().await;
    }
    jojobot_adapters::testing::declare_shipped_kinds_in_the_log_supplying(&pool, &supplied).await;

    // The stack the server serves through: the journaled store that knows what the
    // build supplies, the fold over it, and the index over it, so a search by the
    // name is read too.
    let folded = jojobot_adapters::testing::TestStore::knowing(&pool, supplied)
        .await
        .folded;
    let indexed = Arc::new(
        IndexedMemory::over_reads(folded.reads(), folded.writer()).expect("the search index opens"),
    );
    // The boot opens the ledgers before it fills the fold; an edit is decided over
    // the State they hold.
    folded
        .writer()
        .open_ledgers(&pool)
        .await
        .expect("the ledgers open");
    folded.rebuild().await.expect("the fold loads");
    indexed.rebuild().await.expect("the boot scan reads");
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);

    // **The operator names the record through the stack, as the server does**: the
    // write is logged as a claim on the record and filed in the rows under its
    // handle, and the listing reads the name back.
    let writer = folded.writer();
    {
        let (writes, view) = (
            jojobot_domain::log::claims::Writes::over_log(
                writer.family_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(writer.serial())
            .watched_by(jojobot_domain::log::watch::Watched::by(Arc::new(
                (*folded).clone(),
            ))),
            view.clone(),
        );
        writer
            .run_as_a_job(async move {
                job::within(
                    job::test_job(&Actor::Operator),
                    writes.update_entity(
                        &view,
                        EntityPatch {
                            name: Some("Weekly rounds".into()),
                            aliases: Some(vec!["rounds".into()]),
                            ..Default::default()
                        },
                    ),
                )
                .await
            })
            .await
            .expect("the operator names the view")
            .written()
            .expect("it lands");
    }
    let named = |listed: &[Entity]| {
        listed
            .iter()
            .find(|entity| entity.id == view)
            .map(|entity| (entity.name.clone(), entity.aliases.clone()))
    };
    let found_by_name = || async {
        retrieval
            .search(&SearchQuery::text("Weekly"))
            .await
            .expect("search ok")
            .iter()
            .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id == view))
    };
    let wanted = Some(("Weekly rounds".to_string(), vec!["rounds".to_string()]));
    assert_eq!(
        named(&folded.reads().list_entities(None).await.expect("lists")),
        wanted,
        "the control: the listing wears the operator's name before the unrelated write"
    );
    assert!(
        found_by_name().await,
        "the control: a search finds the record by the operator's name before the write"
    );

    let unrelated = jojobot_domain::log::claims::Writes::over_log(
        writer.family_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial())
    .watched_by(jojobot_domain::log::watch::Watched::by(Arc::new(
        (*folded).clone(),
    )));
    writer
        .run_as_a_job(async move {
            job::within(
                job::test_job(&Actor::Operator),
                unrelated.add_entity(NewEntity::new(
                    EntityId("person:homer".to_string()),
                    "Homer",
                    "fixture",
                )),
            )
            .await
        })
        .await
        .expect("the unrelated entity is added")
        .written()
        .expect("not blocked");
    assert!(
        found_by_name().await,
        "a search by the operator's name no longer finds the record after the unrelated write"
    );
    assert_eq!(
        named(&folded.reads().list_entities(None).await.expect("lists")),
        wanted,
        "the relist after the unrelated write kept the operator's name and aliases"
    );
}
