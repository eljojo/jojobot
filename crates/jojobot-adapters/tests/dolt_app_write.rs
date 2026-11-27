//! **An app's attempt is spent in the transaction of the write it records, in
//! the real store.**
//!
//! The fake spends under its own lock, so it cannot show that the attempt's row
//! and the event land together, or that calls racing on one attempt land one
//! event. This does, against Dolt, and runs the app contract through the plain
//! store and through the fold.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{booted, shared_database};
use jojobot_domain::app::{
    AppOutcome, AppPrincipal, AppSpec, DeployEvent, authorize, hash_token, mint_token,
};
use jojobot_domain::memory::testing::contract as memory;
use jojobot_domain::memory::{EntityId, EntityKind, NewEntity};

#[derive(Clone)]
struct Store {
    _folded: Arc<Folded>,
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<Folded>>) -> Self {
        let folded = folded.into();
        let writer = folded.writer();
        Self {
            writes: jojobot_domain::log::claims::Writes::over_log(
                writer.write_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(writer.serial()),
            reads: folded.reads(),
            _folded: folded,
        }
    }
}

/// **The app contract, through the fold.** An app write runs only as a job of
/// the writer, which the fold owns: the attempt is decided from the ledger the
/// writer opened, never from a plain store.
#[tokio::test]
async fn dolt_satisfies_the_app_contract_when_folded() {
    let pool = shared_database("appcontractfolded")
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let store = (*jojobot_adapters::testing::TestStore::open(&pool)
        .await
        .store)
        .clone();

    memory::run_all_app(&store).await;
}

fn principal() -> AppPrincipal {
    AppPrincipal::from_spec(
        &AppSpec {
            name: "springfield-ci".into(),
            operation: "record_deploy_event".into(),
            thread: "thread:deploys-alpha".into(),
            kind: "event".into(),
            keys: vec!["commit".into(), "host".into()],
            operations: vec![],
            revoked: false,
        },
        &hash_token(&mint_token()),
    )
    .expect("a plain grant")
}

fn event_for(attempt: &str) -> jojobot_domain::app::AppEvent {
    authorize(
        &principal(),
        &DeployEvent {
            attempt_id: attempt.into(),
            fields: [
                ("commit".to_string(), "abc1234".to_string()),
                ("host".to_string(), "host-alpha".to_string()),
            ]
            .into(),
        },
    )
    .expect("inside the grant")
    .into_event(
        "record_deploy_event",
        "2026-10-18T12:00:00Z".into(),
        date(2026, 10, 18),
    )
}

/// **An attempt sent again after a restart writes nothing and answers with its
/// first receipt.** The second writer is built anew over the same store and holds
/// nothing; the attempt is found in the log it replays, and the repeat comes back
/// through the app seam with the first call's handle and address. The store holds
/// one event, and a different attempt, sent through the same new writer, still
/// lands (the control: the new writer is not simply refusing).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attempt_sent_again_after_a_restart_writes_once() {
    let pool = shared_database("app_restart")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    jojobot_adapters::testing::TestStore::open(&pool).await;
    let thread = EntityId("thread:deploys-alpha".into());
    let first_receipt = {
        let memory = Store::of(
            jojobot_adapters::testing::TestStore::over(
                &pool,
                Arc::new(DoltMemory::open(pool.clone()).journaled()),
            )
            .await
            .into_folded(),
        );
        memory
            .writes
            .add_entity(NewEntity::new(thread.clone(), "Deploys Alpha", "fixture"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        let (entity, fact) = memory
            .writes
            .record_app_event(event_for("restart-1"))
            .await
            .expect("answered")
            .landed()
            .expect("the first call lands");
        (entity.id.to_string(), fact.address().to_string())
    };

    // A new writer is a new process: it holds nothing and replays the log.
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::over(
            &pool,
            Arc::new(DoltMemory::open(pool.clone()).journaled()),
        )
        .await
        .into_folded(),
    );
    let again = memory
        .writes
        .record_app_event(event_for("restart-1"))
        .await
        .expect("answered");
    let AppOutcome::Repeat(receipt) = again else {
        panic!("the attempt sent again must answer as a repeat: {again:?}");
    };
    assert_eq!((receipt.handle, receipt.address), first_receipt);
    let events = memory
        .reads
        .list_entities(Some(EntityKind::EVENT))
        .await
        .expect("lists");
    assert_eq!(events.len(), 1, "the repeat wrote no second event");

    memory
        .writes
        .record_app_event(event_for("restart-2"))
        .await
        .expect("answered")
        .landed()
        .expect("a new attempt lands through the new writer");
    assert_eq!(
        memory
            .reads
            .list_entities(Some(EntityKind::EVENT))
            .await
            .expect("lists")
            .len(),
        2
    );
}

/// **Calls racing on one attempt land one event**, and every call is answered
/// with that event's receipt. Each call builds its own event with its own
/// handle, so the only thing that can stop the second is the attempt's row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_racing_on_one_attempt_land_one_event() {
    let pool = shared_database("app_race")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    jojobot_adapters::testing::TestStore::open(&pool).await;
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::over(
            &pool,
            Arc::new(DoltMemory::open(pool.clone()).journaled()),
        )
        .await
        .into_folded(),
    );
    let thread = EntityId("thread:deploys-alpha".into());
    memory
        .writes
        .add_entity(NewEntity::new(thread.clone(), "Deploys Alpha", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");

    // Several rounds, so a race that went one way by luck would not pass.
    for round in 0..6 {
        let attempt = format!("race-{round}");
        let calls = (0..4).map(|_| {
            let memory = memory.clone();
            let event = event_for(&attempt);
            tokio::spawn(async move { memory.writes.record_app_event(event).await })
        });
        let mut landed = 0;
        let mut receipts = Vec::new();
        for call in calls {
            match call.await.expect("the call ran").expect("answered") {
                AppOutcome::Repeat(receipt) => receipts.push((receipt.handle, receipt.address)),
                other => {
                    let (entity, fact) = other
                        .landed()
                        .unwrap_or_else(|| panic!("round {round}: neither landed nor repeated"));
                    landed += 1;
                    receipts.push((entity.id.to_string(), fact.address().to_string()));
                }
            }
        }
        assert_eq!(
            landed, 1,
            "round {round}: exactly one call landed the event"
        );
        assert!(
            receipts.iter().all(|r| r == &receipts[0]),
            "round {round}: every call got the one receipt: {receipts:?}"
        );
        let events = memory
            .reads
            .list_entities(Some(EntityKind::EVENT))
            .await
            .expect("lists");
        assert_eq!(
            events.len(),
            round + 1,
            "round {round}: one event per attempt"
        );
    }
}

mod capture_done_gate {
    //! The checklist contract through the capture job used by the served verb.

    use std::sync::Arc;

    use jiff::civil::date;
    use jojobot_adapters::testing::{booted, shared_database};
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job::{CaptureJob, within};
    use jojobot_domain::log::claims::{ClaimSize, Door, Measures};
    use jojobot_domain::memory::testing::{InMemoryMemory, contract};
    use jojobot_domain::memory::{EntityId, MemoryError, NewFact, document};

    fn job() -> CaptureJob {
        CaptureJob {
            actor: Actor::Operator,
            door: Arc::new(|_, _, _| {
                Ok(Door {
                    actor: Actor::Operator,
                    owned_keys: Default::default(),
                    owner_revoked: false,
                    measures: Measures::default(),
                    runs: Default::default(),
                    run: None,
                    aged_before: None,
                })
            }),
            measure: Arc::new(|_, _, _| Measures {
                claim: Some(ClaimSize {
                    size: 1,
                    room: 100,
                    row: None,
                }),
                ..Measures::default()
            }),
            boot_floor: Arc::new(|_, _| Box::pin(async { None })),
            run_bots: Arc::new(|_| Box::pin(async { Ok(Default::default()) })),
        }
    }

    #[tokio::test]
    async fn capture_done_gate_in_memory() {
        let memory = InMemoryMemory::booted();
        within(
            job(),
            contract::done_open_entries::done_is_refused_while_a_checklist_has_an_open_entry(
                &memory,
            ),
        )
        .await;
    }

    #[tokio::test]
    async fn capture_done_gate_on_dolt() {
        let pool = shared_database("capturedonegate").await.expect("database");
        booted(&pool).await;
        let memory = jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded();
        let writer = memory.writer();
        let writes = jojobot_domain::log::claims::Writes::over_log(
            writer.write_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial());
        let reads = memory.reads();
        within(job(), async {
            done_gate(&writes, &reads).await;
            let work = EntityId("work:contract-done-gate".into());
            let list = EntityId("list:contract-done-gate-steps".into());
            let open = writes
                .capture(NewFact {
                    fields: [(document::ORDER.into(), "o".into())].into(),
                    ..NewFact::about(list, "another step", date(2026, 11, 2))
                })
                .await
                .expect("the entry lands")
                .written()
                .expect("the entry is admitted");
            let status = NewFact {
                fields: [("status".into(), "done".into())].into(),
                ..NewFact::about(work.clone(), "a claim status", date(2026, 11, 2))
            };
            writes
                .capture(NewFact {
                    sets: ["status".to_string()].into_iter().collect(),
                    fields: [("status".into(), "now".into())].into(),
                    ..status.clone()
                })
                .await
                .expect("leaving done is allowed")
                .written()
                .expect("the status is admitted");
            let own = writes
                .capture(status.clone())
                .await
                .expect("an own status does not finish the work")
                .written()
                .expect("the claim is admitted");
            assert_eq!(own.fields["status"], "done");
            assert!(own.sets.is_empty());
            assert_eq!(reads.fields(&work).await.expect("reads")["status"], "now");
            let refused = writes
                .capture(NewFact {
                    sets: ["status".to_string()].into_iter().collect(),
                    ..status
                })
                .await
                .expect_err("setting done is refused with an open entry");
            let MemoryError::InvalidFact(message) = refused else {
                panic!("expected the done gate, got {refused:?}");
            };
            assert!(message.contains(&open.address().to_string()), "{message}");
        })
        .await;
        memory.writer().drain().await;
    }
    async fn done_gate(
        writes: &jojobot_domain::log::claims::Writes,
        reads: &jojobot_domain::log::claims::Reads,
    ) {
        let work = EntityId("work:contract-done-gate".into());
        let list = EntityId("list:contract-done-gate-steps".into());
        for entity in [
            jojobot_domain::memory::NewEntity::new(
                work.clone(),
                "contract-done-gate",
                "contract-fixture",
            ),
            jojobot_domain::memory::NewEntity {
                parent: Some(work.clone()),
                ..jojobot_domain::memory::NewEntity::new(
                    list.clone(),
                    "contract-done-gate steps",
                    "contract-fixture",
                )
            },
        ] {
            writes
                .add_entity(entity)
                .await
                .expect("add")
                .written()
                .expect("not blocked");
        }
        let capture = async |fact: NewFact| {
            writes
                .capture(fact)
                .await
                .expect("capture")
                .written()
                .expect("not blocked")
        };
        let status = |thing: &EntityId, word: &str| NewFact {
            fields: [("status".into(), word.to_string())].into(),
            sets: ["status".to_string()].into_iter().collect(),
            ..NewFact::about(thing.clone(), "the status", date(2026, 11, 2))
        };
        capture(NewFact {
            fields: [("tick".into(), "sink".into())].into(),
            sets: ["tick".to_string()].into_iter().collect(),
            ..NewFact::about(list.clone(), "the setting", date(2026, 11, 2))
        })
        .await;
        let entry = async |words: &str, order: &str| {
            capture(NewFact {
                fields: [(document::ORDER.into(), order.to_string())].into(),
                ..NewFact::about(list.clone(), words, date(2026, 11, 2))
            })
            .await
        };
        let tick = async |entry: &jojobot_domain::memory::Fact, act: &str| {
            capture(NewFact {
                fields: [
                    (
                        jojobot_domain::memory::entries::TICK_ENTRY.into(),
                        entry.id.0.clone(),
                    ),
                    (
                        jojobot_domain::memory::entries::TICK_ACT.into(),
                        act.to_string(),
                    ),
                ]
                .into(),
                ..NewFact::about(list.clone(), "a tick", date(2026, 11, 2))
            })
            .await;
        };
        let refusal_text = |refused| match refused {
            MemoryError::InvalidFact(message) => message,
            other => panic!("expected InvalidFact, got {other:?}"),
        };
        capture(status(&work, "now")).await;
        let first = entry("first step", "m").await;
        let second = entry("second step", "n").await;

        let message = refusal_text(
            writes
                .capture(status(&work, "done"))
                .await
                .expect_err("done is refused with two open entries"),
        );
        for entry in [&first, &second] {
            assert!(
                message.contains(&entry.address().to_string()),
                "the refusal names {}: {message}",
                entry.address()
            );
        }
        assert_eq!(
            reads.fields(&work).await.expect("reads")["status"],
            "now",
            "a refused write leaves the status as it was"
        );

        tick(&first, "done").await;
        let message = refusal_text(
            writes
                .capture(status(&work, "done"))
                .await
                .expect_err("done is still refused with one open entry"),
        );
        assert!(message.contains(&second.address().to_string()), "{message}");
        assert!(
            !message.contains(&first.address().to_string()),
            "a ticked entry is not named: {message}"
        );

        tick(&second, "dropped").await;
        capture(status(&work, "done")).await;
        assert_eq!(reads.fields(&work).await.expect("reads")["status"], "done");
    }
}

/// **An app event's first claim is decided over the State after the creation it
/// follows.** The claim names the event itself, which exists only in this event's
/// own batch: as the object of its edge and as a record it refers to. Both land,
/// and the claim reads back on the event with the edge it carries.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_events_first_claim_may_name_the_event_it_creates() {
    let pool = shared_database("app_first_claim_names_event")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    booted(&pool).await;
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    memory
        .writes
        .add_entity(NewEntity::new(
            EntityId("thread:deploys-alpha".into()),
            "Deploys Alpha",
            "fixture",
        ))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let mut event = event_for("names-itself");
    event.first.edge = Some(jojobot_domain::memory::Edge {
        shape: jojobot_domain::memory::EdgeShape::About,
        object: event.entity.id.clone(),
    });
    event.first.refs = vec![event.entity.id.clone()];
    let (entity, fact) = memory
        .writes
        .record_app_event(event)
        .await
        .expect("answered")
        .landed()
        .expect("a claim naming its own event lands");
    let recalled = memory.reads.recall(&entity.id).await.expect("recalls");
    let held = recalled
        .iter()
        .find(|held| held.id == fact.id)
        .expect("the first claim is on the event");
    assert_eq!(
        held.edge.as_ref().map(|edge| edge.object.clone()),
        Some(entity.id.clone())
    );
}
