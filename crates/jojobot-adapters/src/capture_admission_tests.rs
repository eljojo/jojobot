//! The capture job on a real store: what it admits is sealed with the commit
//! and answered by the claims State, what it refuses leaves nothing, and a
//! measure is taken on the State the job finds, not on one before it.

use jojobot_domain::log::LogStore;
use jojobot_domain::testing::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use jiff::civil::date;
use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::job::{CaptureJob, within};
use jojobot_domain::log::claims::{BootFloor, ClaimEvent, ClaimSize, KindId, ObjectBody, State};
use jojobot_domain::log::{Event, ObjectId, Position, RecordId, RunId};
use jojobot_domain::memory::{EntityId, Fact, Guarded, MemoryError, NewFact, Provenance, Standing};

use crate::dolt::Dolt;
use crate::ledger_seam::Seam;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::{Writer, sql};

fn at() -> Timestamp {
    Timestamp::from_second(1_700_000_000).expect("a moment")
}

fn envelope(payload: ClaimEvent) -> Event<ClaimEvent> {
    Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: None,
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: Some(at()),
        imported_source_time: None,
        payload,
    }
}

fn homer() -> ObjectId {
    ObjectId("k1".into())
}

/// **The log a boot leaves before it serves**: the things below, then the shipped
/// kinds the State declares, because a handle is judged against the kinds the State
/// holds.
fn seeded() -> Vec<Event<ClaimEvent>> {
    let mut events = seeded_things();
    events.extend(jojobot_domain::log::claims::import::reconcile_kinds(
        &jojobot_domain::log::claims::State::default(),
        &jojobot_domain::memory::kinds::SHIPPED,
        &[],
    ));
    events
}

fn seeded_things() -> Vec<Event<ClaimEvent>> {
    vec![
        envelope(ClaimEvent::ObjectCreated {
            object: homer(),
            body: ObjectBody {
                kind: KindId("person".into()),
                parent: None,
                name: "person:homer".into(),
                source: "operator".into(),
                aliases: Vec::new(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        }),
        envelope(ClaimEvent::AddressBound {
            object: homer(),
            address: "person:homer".into(),
        }),
        envelope(ClaimEvent::ObjectCreated {
            object: ObjectId("k2".into()),
            body: ObjectBody {
                kind: KindId("bot".into()),
                parent: None,
                name: "bot:alpha".into(),
                source: "operator".into(),
                aliases: Vec::new(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        }),
        envelope(ClaimEvent::AddressBound {
            object: ObjectId("k2".into()),
            address: "bot:alpha".into(),
        }),
        // A record the build supplies, held under an identity of its own: the import
        // creates and binds it, and the overlay on it is a capture.
        envelope(ClaimEvent::ObjectCreated {
            object: jojobot_domain::log::claims::import::supply_identity("view:loops"),
            body: ObjectBody {
                kind: KindId("view".into()),
                parent: None,
                name: "The loops view".into(),
                source: "jojobot".into(),
                aliases: Vec::new(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        }),
        envelope(ClaimEvent::AddressBound {
            object: jojobot_domain::log::claims::import::supply_identity("view:loops"),
            address: "view:loops".into(),
        }),
        // A claim on the bot that a run first wrote: the door asks whose run it is.
        Event {
            run: Some(RunId("run-x".into())),
            ..envelope(ClaimEvent::RecordCreated {
                record: RecordId("seed-record".into()),
                claim: build_claim_body(
                    "f1",
                    ObjectId("k2".into()),
                    "an earlier thought",
                    date(2026, 4, 1),
                )
                .with_provenance(Provenance::Testimony)
                .with_standing(Standing::Settled),
            })
        },
    ]
}

/// A store whose log holds homer, read by a writer that opens after the seed.
async fn world(name: &str) -> (Scratch, Dolt, sqlx::MySqlPool, sql::Pool, Writer) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&store).await;
    let pool = sql::Pool::from(store.clone());
    let seeding = Writer::default();
    {
        let (opener, pool) = (seeding.clone(), pool.clone());
        seeding
            .run(async move {
                let seam = opener.ensure_seam(&pool).await.unwrap();
                let mut tx = pool.writer().begin().await.unwrap();
                let pending = seam
                    .stage_members(&mut tx, Seam::members(Vec::new(), seeded()), at())
                    .await
                    .unwrap();
                sql::commit(tx).await.unwrap();
                pending.committed();
            })
            .await;
    }
    seeding.drain().await;
    drop(seeding);
    (scratch, server, store, pool, Writer::default())
}

/// Capture one claim about homer, and note how many claims homer holds as its size is asked.
async fn capture_once(
    writer: &Writer,
    pool: &sqlx::MySqlPool,
    saw: Arc<Mutex<Vec<(usize, bool)>>>,
) -> Fact {
    let memory = declared(writer, pool).await;
    let size = move |state: &State, _: &EntityId, claim: Option<&Fact>| {
        let held = state.live_records(&homer()).len();
        let stamped = claim.is_some_and(|claim| claim.inserted_at.is_some());
        saw.lock().unwrap().push((held, stamped));
        Some(ClaimSize {
            size: 1,
            room: 100,
            row: None,
        })
    };
    let job = CaptureJob {
        size: Arc::new(size),
        ..job()
    };
    let fact = build_new_fact(
        EntityId("person:homer".into()),
        "a claim",
        date(2026, 4, 19),
    );
    let written = within(job, writer.run(async move { memory.capture(fact).await })).await;
    written
        .expect("the capture is admitted")
        .written()
        .expect("nothing blocks it")
}

/// **An admitted capture is sealed with the commit and the State answers it.**
#[tokio::test]
async fn an_admitted_capture_is_sealed_and_the_state_answers_it() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-admitted").await;
    crate::testing::open_seam(&writer, &store).await;
    let cursor = writer.seam().unwrap().applied().unwrap();
    let saw = Arc::new(Mutex::new(Vec::new()));
    let fact = capture_once(&writer, &store, saw).await;

    let batches = writer
        .shared_log(&store)
        .read_from(cursor, 10)
        .await
        .unwrap();
    assert_eq!(batches.len(), 1, "one batch for the one transaction");
    let seam = writer.seam().expect("the seam is open");
    let record = RecordId(fact_record(&seam, "f1"));
    let held = seam.read_claims(|state| state.fact(&record));
    assert_eq!(
        held,
        Some(fact),
        "the State answers the claim the commit sealed"
    );
    writer.drain().await;
    server.stop().await;
}

/// **The fact the State serves for an admitted capture says when it was inserted**:
/// the moment of the write that admitted it.
#[tokio::test]
async fn an_admitted_capture_is_served_with_the_moment_it_was_inserted() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-inserted").await;
    let before = Timestamp::now();
    let fact = capture_once(&writer, &store, Default::default()).await;
    let inserted = fact
        .inserted_at
        .expect("the claim says when it was inserted");
    assert!(
        before <= inserted && inserted <= Timestamp::now(),
        "{inserted}"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A seam opened over the log serves the moment a claim was inserted**, the one
/// the admitting job stamped: it is read back from the log, not remembered.
#[tokio::test]
async fn a_reopened_seam_serves_the_moment_a_claim_was_inserted() {
    let (_scratch, mut server, store, pool, writer) = world("capture-job-inserted-replay").await;
    let fact = capture_once(&writer, &store, Default::default()).await;
    writer.drain().await;
    // The first writer keeps the store's connection until it is dropped.
    drop(writer);

    let reopened = Writer::default();
    let seam = {
        let (opener, pool) = (reopened.clone(), pool.clone());
        reopened
            .run(async move { opener.ensure_seam(&pool).await })
            .await
            .expect("the seam opens")
    };
    let record = RecordId(fact_record(&seam, "f1"));
    let replayed = seam.read_claims(|state| state.fact(&record));
    assert_eq!(
        replayed
            .expect("the replayed State holds the fact")
            .inserted_at,
        fact.inserted_at
    );
    reopened.drain().await;
    server.stop().await;
}

/// **A capture through a spelling the thing gave up is a capture of the thing**,
/// written under the handle it wears now: the caller typed a former handle and the
/// record is served under the current one.
#[tokio::test]
async fn a_capture_through_a_former_handle_is_written_under_the_current_one() {
    let (_scratch, mut server, store, pool, writer) = world("capture-job-former").await;
    {
        let (opener, pool) = (writer.clone(), pool.clone());
        writer
            .run(async move {
                let seam = opener.ensure_seam(&pool).await.unwrap();
                let mut tx = pool.writer().begin().await.unwrap();
                let renamed = vec![
                    envelope(ClaimEvent::AddressRetired {
                        object: homer(),
                        address: "person:homer".into(),
                        day: date(2026, 4, 20),
                    }),
                    envelope(ClaimEvent::AddressBound {
                        object: homer(),
                        address: "person:marge".into(),
                    }),
                ];
                let pending = seam
                    .stage_members(&mut tx, Seam::members(Vec::new(), renamed), at())
                    .await
                    .unwrap();
                sql::commit(tx).await.unwrap();
                pending.committed();
            })
            .await;
    }
    let memory = declared(&writer, &store).await;
    let fact = build_new_fact(
        EntityId("person:homer".into()),
        "typed under the old handle",
        date(2026, 4, 19),
    );
    let written = within(job(), writer.run(async move { memory.capture(fact).await })).await;
    let Ok(Guarded::Written(fact)) = written else {
        panic!("a former handle is admitted: {written:?}");
    };
    assert_eq!(
        fact.home.0, "person:marge",
        "served under the current handle"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A bot's write is filed under the id the bot is filed under**, never under the
/// handle it wore at the write, so a rename of the bot does not change whose write
/// it was (rule 268).
#[tokio::test]
async fn a_bots_write_is_filed_under_its_id_and_not_its_handle() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-actor-id").await;
    let memory = declared(&writer, &store).await;
    let fact = build_new_fact(
        EntityId("person:homer".into()),
        "written by a bot",
        date(2026, 4, 19),
    );
    let bot = Actor::Bot(EntityId("person:homer".into()));
    let filed = within(
        job_as(bot),
        writer.run(async move {
            let Ok(Guarded::Written(fact)) = memory.capture(fact).await else {
                panic!("the capture is admitted");
            };
            let seam = crate::writer::Writer::current()
                .and_then(|writer| writer.seam())
                .expect("the writer holds its seam");
            seam.read_claims(|state| {
                let located = state.claim_at(&fact.address().to_string())?;
                state.record(&located.record)?.first_writer.clone()
            })
        }),
    )
    .await;
    assert_eq!(
        filed,
        Some(Actor::Bot(EntityId(homer().0))),
        "the write is filed under the id the bot is filed under"
    );
    writer.drain().await;
    server.stop().await;
}

/// **An engine record written inside a bot's run stays the engine's own**: the run
/// names a bot, and the first writer of the claim is still the engine actor.
#[tokio::test]
async fn an_engine_record_made_in_a_bots_run_stays_the_engines() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-run-engine").await;
    let memory = declared(&writer, &store).await;
    let mut fact = build_new_fact(
        EntityId("person:homer".into()),
        "written by the engine in a run",
        date(2026, 4, 19),
    );
    fact.session = Some("sb01".into());
    let engine = Actor::System("first_claim".into());
    let filed = filed_in_a_run_of_homer(&writer, memory, fact, engine.clone()).await;
    assert_eq!(filed, Some(engine), "the first writer is the engine");
    writer.drain().await;
    server.stop().await;
}

/// The first writer of a capture made under `actor` in a run that belongs to
/// `person:homer`.
async fn filed_in_a_run_of_homer(
    writer: &Writer,
    memory: Arc<jojobot_domain::log::claims::Writes>,
    fact: NewFact,
    actor: Actor,
) -> Option<Actor> {
    crate::testing::start_run(writer, "sb01", "person:homer").await;
    within(
        job_as(actor),
        writer.run(async move {
            let Ok(Guarded::Written(fact)) = memory.capture(fact).await else {
                panic!("the capture is admitted");
            };
            let seam = crate::writer::Writer::current()
                .and_then(|writer| writer.seam())
                .expect("the writer holds its seam");
            seam.read_claims(|state| {
                let located = state.claim_at(&fact.address().to_string())?;
                state.record(&located.record)?.first_writer.clone()
            })
        }),
    )
    .await
}

/// **A refused capture leaves nothing**: no event in the log, no record held.
#[tokio::test]
async fn a_refused_capture_leaves_nothing() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-refused").await;
    let memory = declared(&writer, &store).await;
    let cursor = writer.seam().unwrap().applied().unwrap();
    let fact = build_new_fact(
        EntityId("person:marge".into()),
        "a claim",
        date(2026, 4, 19),
    );
    let refused = within(job(), writer.run(async move { memory.capture(fact).await })).await;
    assert!(
        matches!(refused, Ok(Guarded::Blocked { .. })),
        "an unknown subject is blocked: {refused:?}"
    );

    assert!(
        writer
            .shared_log(&store)
            .read_from(cursor, 10)
            .await
            .unwrap()
            .is_empty(),
        "the log holds only the seed"
    );
    writer.drain().await;
    server.stop().await;
}

/// **The measure is taken on the State the job finds.** Two captures submitted
/// back to back: the second one's measure sees the first one's record.
#[tokio::test]
async fn a_measure_sees_the_state_the_earlier_write_left() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-measured").await;
    let saw = Arc::new(Mutex::new(Vec::new()));
    capture_once(&writer, &store, saw.clone()).await;
    let first = saw.lock().unwrap().last().expect("it was measured").0;
    capture_once(&writer, &store, saw.clone()).await;
    let second = saw.lock().unwrap().last().expect("it was measured").0;
    assert_eq!(
        second,
        first + 1,
        "the second measure saw the claim the first left"
    );
    writer.drain().await;
    server.stop().await;
}

/// **The claim a measure is taken on already carries the moment of the write**, so the rule that
/// decides it never sees a claim that would be taken for one from before stamps.
#[tokio::test]
async fn the_claim_a_measure_sees_carries_the_moment_of_the_write() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-moment").await;
    let saw = Arc::new(Mutex::new(Vec::new()));
    capture_once(&writer, &store, saw.clone()).await;
    assert!(
        saw.lock().unwrap().iter().all(|(_, stamped)| *stamped),
        "a claim with no moment"
    );
    writer.drain().await;
    server.stop().await;
}

fn job() -> CaptureJob {
    job_as(Actor::Operator)
}

fn job_as(actor: Actor) -> CaptureJob {
    let size = |_: &State, _: &EntityId, _: Option<&Fact>| {
        Some(ClaimSize {
            size: 1,
            room: 100,
            row: None,
        })
    };
    CaptureJob {
        actor,
        size: Arc::new(size),
        boot: None,
    }
}

/// A job whose boot render answers `floor`, counting how often it is asked.
fn job_with_boot(floor: Option<BootFloor>, asked: Arc<AtomicUsize>) -> CaptureJob {
    CaptureJob {
        boot: Some(Arc::new(move |view, bot| {
            asked.fetch_add(1, Ordering::SeqCst);
            let after = view
                .claims
                .resolve(bot.as_str())
                .is_some_and(|home| !view.claims.starred_rules(home).is_empty());
            floor
                .as_ref()
                .map(|floor| jojobot_domain::log::claims::BootSize {
                    total: if after { floor.after } else { floor.before },
                    parts: floor.parts.clone(),
                })
        })),
        ..job()
    }
}

/// **The store's capture, called with a job, is decided over the State.** The
/// fact it returns is the State's own read of the record; a name nothing holds
/// is a block; neither the old tables nor a second route is written.
#[tokio::test]
async fn the_ports_capture_with_a_job_is_decided_over_the_state() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-port").await;
    let memory = declared(&writer, &store).await;
    let written = {
        let memory = Arc::clone(&memory);
        let fact = build_new_fact(
            EntityId("person:homer".into()),
            "a claim",
            date(2026, 4, 19),
        );
        within(job(), writer.run(async move { memory.capture(fact).await })).await
    };
    let Ok(Guarded::Written(fact)) = written else {
        panic!("the capture is decided over the State: {written:?}");
    };
    assert_eq!(fact.id.0, "f1");
    assert_eq!(fact.home.0, "person:homer");
    assert_eq!(fact.content, "a claim");
    let seam = writer.seam().expect("the seam is open");
    // The record is named first: the seam's lock is not reentrant, so a read of
    // the State cannot ask the seam again inside itself.
    let record = RecordId(fact_record(&seam, "f1"));
    assert_eq!(
        seam.read_claims(|state| state.fact(&record)),
        Some(fact),
        "the State serves the fact the port returned"
    );

    let blocked = {
        let memory = Arc::clone(&memory);
        let fact = build_new_fact(
            EntityId("person:marge".into()),
            "a claim",
            date(2026, 4, 19),
        );
        within(job(), writer.run(async move { memory.capture(fact).await })).await
    };
    assert!(
        matches!(blocked, Ok(Guarded::Blocked { .. })),
        "a name nothing holds is a block: {blocked:?}"
    );
    writer.drain().await;
    server.stop().await;
}

/// The record that carries `label`, as the State holds it.
fn fact_record(seam: &Arc<crate::ledger_seam::Seam>, label: &str) -> String {
    seam.read_claims(|state| {
        let home = state.resolve("person:homer").cloned().expect("homer");
        state
            .live_records(&home)
            .into_iter()
            .find(|held| held.label == label)
            .map(|held| held.record.0)
            .expect("the record is held")
    })
}

fn starred(subject: &str) -> NewFact {
    build_new_fact(EntityId(subject.into()), "a rule", date(2026, 4, 19))
        .with_fields([("starred".to_string(), "true".to_string())].into())
        .with_sets(["starred".to_string()].into())
}

/// **A star that makes the boot too heavy is refused, and nothing is written.**
/// The boot render is handed to the job as a callback, and the job asks it for
/// a write that stars a rule: without that, the refusal would drop silently.
/// **The engine's own record is admitted for the engine and refused for a verb.**
/// A key jojobot writes itself is the engine's to write: the release-notes ledger
/// is one, and the job of the engine's writes names the system as the actor.
#[tokio::test]
async fn a_key_jojobot_writes_is_admitted_for_the_engine_and_refused_for_a_verb() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-engine").await;
    let memory = declared(&writer, &store).await;
    let record = || {
        let mut fact = build_new_fact(
            EntityId("person:homer".into()),
            "a record of the engine",
            date(2026, 4, 19),
        );
        fact.fields = BTreeMap::from([("engine_record".to_string(), "restore".to_string())]);
        fact
    };
    let as_a_verb = {
        let (memory, fact) = (Arc::clone(&memory), record());
        within(job(), writer.run(async move { memory.capture(fact).await })).await
    };
    assert!(
        !matches!(as_a_verb, Ok(Guarded::Written(_))),
        "a verb does not write the engine's key: {as_a_verb:?}"
    );
    let as_the_engine = {
        let (memory, fact) = (Arc::clone(&memory), record());
        let engine = job_as(Actor::System("jojobot".into()));
        within(
            engine,
            writer.run(async move { memory.capture(fact).await }),
        )
        .await
    };
    assert!(
        matches!(as_the_engine, Ok(Guarded::Written(_))),
        "the engine writes its own key: {as_the_engine:?}"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A capture that changes the spec of a bot request is numbered once, by the
/// writer, in the batch of the act.** The store is asked with a job, and the log
/// holds one write of the generation for each spec the request had.
#[tokio::test]
async fn a_capture_of_a_request_spec_through_the_port_is_numbered_once() {
    let (_scratch, mut server, store, pool, writer) = world("capture-job-generation").await;
    {
        let (opener, pool) = (writer.clone(), pool.clone());
        writer
            .run(async move {
                let seam = opener.ensure_seam(&pool).await.unwrap();
                let mut tx = pool.writer().begin().await.unwrap();
                let request = vec![
                    envelope(ClaimEvent::ObjectCreated {
                        object: ObjectId("k9".into()),
                        body: ObjectBody {
                            kind: KindId("bot-request".into()),
                            parent: None,
                            name: "bot-request:alpha".into(),
                            source: "operator".into(),
                            aliases: Vec::new(),
                            boot: None,
                            metadata: Default::default(),
                            archived: false,
                            bound_to: None,
                        },
                    }),
                    envelope(ClaimEvent::AddressBound {
                        object: ObjectId("k9".into()),
                        address: "bot-request:alpha".into(),
                    }),
                ];
                let pending = seam
                    .stage_members(&mut tx, Seam::members(Vec::new(), request), at())
                    .await
                    .unwrap();
                sql::commit(tx).await.unwrap();
                pending.committed();
            })
            .await;
    }
    let memory = declared(&writer, &store).await;
    for desired in ["running", "stopped", "stopped"] {
        let memory = Arc::clone(&memory);
        let mut fact = build_new_fact(
            EntityId("bot-request:alpha".into()),
            "a spec",
            date(2026, 4, 19),
        );
        fact.fields = BTreeMap::from([("desired".to_string(), desired.to_string())]);
        fact.sets = BTreeSet::from(["desired".to_string()]);
        let written = within(job(), writer.run(async move { memory.capture(fact).await })).await;
        assert!(
            matches!(written, Ok(Guarded::Written(_))),
            "the capture is admitted: {written:?}"
        );
    }
    let seam = writer.seam().expect("the seam is open");
    let held = seam.read_claims(|state| state.fields(&ObjectId("k9".into()), &[]));
    assert_eq!(held.get("generation").map(String::as_str), Some("2"));
    let numbers: Vec<String> = writer
        .shared_log(&store)
        .read_from(Position(0), 100)
        .await
        .unwrap()
        .iter()
        .flat_map(|batch| batch.members().to_vec())
        .filter_map(|member| crate::claims_log::codec::decode_own(&member).ok().flatten())
        .filter_map(|event| match event.payload {
            ClaimEvent::FieldWritten {
                key,
                write: jojobot_domain::log::claims::FieldValue::Set(value),
                ..
            } if key.0 == "generation" => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(
        numbers,
        ["1", "2"],
        "one number for each spec, none for the resend"
    );
    writer.drain().await;
    server.stop().await;
}

#[tokio::test]
async fn a_star_that_makes_the_boot_too_heavy_is_refused_and_writes_nothing() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-boot-heavy").await;
    let memory = declared(&writer, &store).await;
    let cursor = writer.seam().unwrap().applied().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let heavy = BootFloor {
        after: jojobot_domain::text::BOOT_ANSWER.budget + 1,
        before: 0,
        parts: Vec::new(),
        stamp_margin: 0,
    };
    let refused = {
        let memory = Arc::clone(&memory);
        within(
            job_with_boot(Some(heavy), Arc::clone(&asked)),
            writer.run(async move { memory.capture(starred("bot:alpha")).await }),
        )
        .await
    };
    assert!(
        matches!(refused, Err(MemoryError::BootTooHeavy { .. })),
        "an over-budget star is refused: {refused:?}"
    );
    assert_eq!(
        asked.load(Ordering::SeqCst),
        2,
        "an overgrown boot asks after, then before"
    );
    let tail = writer
        .shared_log(&store)
        .read_from(cursor, 10)
        .await
        .unwrap();
    assert!(
        tail.is_empty(),
        "the refused star wrote nothing: cursor={cursor:?}, batches={:?}",
        tail.iter().map(|batch| batch.range()).collect::<Vec<_>>()
    );
    writer.drain().await;
    server.stop().await;
}

/// **The boot is asked only of a write that could grow it**, and a boot that
/// cannot be read passes.
#[tokio::test]
async fn the_boot_is_asked_only_of_a_write_that_could_grow_it() {
    let (_scratch, mut server, store, _pool, writer) = world("capture-job-boot-asked").await;
    let memory = declared(&writer, &store).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let capture = |fact: NewFact| {
        let memory = Arc::clone(&memory);
        let job = job_with_boot(None, Arc::clone(&asked));
        within(job, writer.run(async move { memory.capture(fact).await }))
    };
    let plain = build_new_fact(EntityId("bot:alpha".into()), "a note", date(2026, 4, 19));
    assert!(matches!(capture(plain).await, Ok(Guarded::Written(_))));
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "a plain write is not asked"
    );
    assert!(
        matches!(capture(starred("bot:alpha")).await, Ok(Guarded::Written(_))),
        "a boot that cannot be read passes"
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1, "a star is asked");
    let fits = BootFloor {
        after: 2,
        before: 1,
        parts: Vec::new(),
        stamp_margin: 0,
    };
    let once = Arc::new(AtomicUsize::new(0));
    let fits = job_with_boot(Some(fits), Arc::clone(&once));
    let memory = Arc::clone(&memory);
    assert!(matches!(
        within(
            fits,
            writer.run(async move { memory.capture(starred("bot:alpha")).await })
        )
        .await,
        Ok(Guarded::Written(_))
    ));
    assert_eq!(
        once.load(Ordering::SeqCst),
        1,
        "a star that fits asks only after"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A store's memory with the shipped kinds declared in it**, as a booted store
/// holds them: admission asks the store's own kinds, so a case that opens a bare
/// store would be refused for want of them.

#[tokio::test]
async fn the_claim_carrying_an_overlay_on_a_supplied_record_is_a_capture_the_state_answers() {
    use jojobot_domain::memory::owned::is_overlay_key;

    let (_scratch, mut server, store, _pool, writer) = world("capture-job-overlay").await;
    let memory = declared(&writer, &store).await;
    // The name edit creates the engine's overlay claim through the public write
    // handle; an ordinary capture cannot set engine-owned overlay keys.
    let subject = EntityId("view:loops".into());
    let written = {
        let memory = Arc::clone(&memory);
        within(
            job(),
            writer.run(async move {
                let patch = build_entity_patch()
                    .with_name(Some("Weekly rounds".into()))
                    .with_aliases(Some(vec!["Rounds".into()]));
                memory.update_entity(&subject, patch).await
            }),
        )
        .await
    };
    let Ok(Guarded::Written(entity)) = written else {
        panic!("the claim on a supplied record is admitted: {written:?}");
    };
    assert_eq!(entity.name, "Weekly rounds");
    let seam = writer.seam().expect("the seam is open");
    let (fields, held) = seam
        .read_claims(|state| {
            let object = state.resolve("view:loops")?;
            let (_, _, held) = state.thing_as_read("view:loops", &state.declared_types())?;
            // Served fields hide overlay keys; their stored settings remain in
            // the key history of the supplied record.
            Some((state.key_trails_served(object).history, held))
        })
        .expect("the State holds the supplied record");
    assert_eq!(held, 1, "the overlay is one claim on the record");
    assert!(
        fields.keys().any(|key| is_overlay_key(key)),
        "the overlay's keys reach the record in the State: {fields:?}"
    );
    writer.drain().await;
    server.stop().await;
}

async fn declared(
    writer: &Writer,
    pool: &sqlx::MySqlPool,
) -> Arc<jojobot_domain::log::claims::Writes> {
    crate::testing::open_seam(writer, pool).await;
    Arc::new(
        jojobot_domain::log::claims::Writes::over_log(writer.family_port(), Clock::Real)
            .serialised_by(writer.serial()),
    )
}
