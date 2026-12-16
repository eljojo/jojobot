//! A writer adds its claims events to the transaction's one batch through the
//! writer's job context, and the commit seals them with the request's ledger
//! event. The call sites of the commit do not change.

use jiff::Timestamp;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::LogStore;
use jojobot_domain::log::claims::{ClaimEvent, KindId, ObjectBody};
use jojobot_domain::log::{Event, ObjectId, Position, RunId};
use jojobot_domain::memory::EntityId;
use jojobot_domain::request::{self, Request, RequestId, Scope};

use crate::dolt::Dolt;
use crate::testing::{Scratch, free_port, migrated_database};
use crate::writer::requests;
use crate::writer::{Writer, sql};

/// The batches a store holds before a case writes: the import, the kinds the boot
/// declares, the supply reconcile, and the caller seeded through the write port.
const OPENED: usize = 4;

/// The thing a transaction creates beside its commit. The caller of the request, homer,
/// is held by the claims State before any of it, as a bot of a booted store is.
fn marge() -> ObjectId {
    ObjectId("person:marge".into())
}

fn created() -> Vec<Event<ClaimEvent>> {
    vec![Event {
        event_kind: String::new(),
        meaning_version: 1,
        actor: None,
        run: Some(RunId("run-a".into())),
        session_card: None,
        request: None,
        part: None,
        occurred_at: None,
        written_at: Some(Timestamp::from_second(1_700_000_000).expect("a moment")),
        imported_source_time: None,
        payload: ClaimEvent::ObjectCreated {
            object: marge(),
            body: ObjectBody {
                kind: KindId("person".into()),
                parent: None,
                name: "person:marge".into(),
                source: "operator".into(),
                aliases: Vec::new(),
                boot: None,
                metadata: Default::default(),
                archived: false,
                bound_to: None,
            },
        },
    }]
}

fn scope() -> std::sync::Arc<Scope> {
    Scope::new(Request {
        bot: EntityId("person:homer".into()),
        id: RequestId::parse("alpha").expect("a valid request id"),
        verb: "capture".into(),
        digest: "digest-alpha".into(),
    })
}

async fn store_with_homer(name: &str) -> (Scratch, Dolt, sqlx::MySqlPool, sql::Pool, Writer) {
    let scratch = Scratch::new(name);
    let server = Dolt::start(&scratch.0, free_port()).await.unwrap();
    let store = migrated_database(&server, "alpha").await.unwrap();
    crate::testing::begin_fresh_log(&store).await;
    crate::testing::declare_shipped_kinds_in_the_log(&store).await;
    {
        let writer = Writer::default();
        crate::testing::open_seam(&writer, &store).await;
        let writes =
            jojobot_domain::log::claims::Writes::over_log(writer.family_port(), Clock::Real)
                .serialised_by(writer.serial());
        writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId("person:homer".into()),
                "Homer",
                "fixture",
            ))
            .await
            .unwrap()
            .written()
            .unwrap();
        writer.drain().await;
    }
    let pool = sql::Pool::from(store.clone());
    (scratch, server, store, pool, Writer::default())
}

/// **One transaction, one batch**: the request's ledger event and the emitted
/// claims events are sealed together at consecutive positions, and the seam
/// applies both.
#[tokio::test]
async fn a_commit_seals_the_emitted_claims_with_the_requests_ledger_event() {
    let (_scratch, mut server, store, pool, writer) = store_with_homer("emission-one-batch").await;

    {
        let pool = pool.clone();
        writer
            .run(async move {
                Box::pin(request::within(
                    scope(),
                    request::armed(async {
                        let tx = pool.begin().await.unwrap();
                        sql::emitted::emit(created()).unwrap();
                        requests::commit(tx, &Clock::default(), || "{}".into())
                            .await
                            .unwrap();
                    }),
                ))
                .await;
            })
            .await;
    }

    let batches = writer
        .shared_log(&store)
        .read_from(Position(0), 10)
        .await
        .unwrap();
    // The first batches are the ones the database was opened with.
    assert_eq!(batches.len(), OPENED + 1, "one batch for one transaction");
    assert_eq!(
        batches[OPENED].members().len(),
        2,
        "the ledger member and the emitted claims event"
    );
    assert_eq!(
        batches[OPENED].range().last.0 - batches[OPENED - 1].range().last.0,
        2,
        "the two members follow the batch before them"
    );
    let seam = writer.seam().expect("the seam opened with the first begin");
    assert!(
        seam.read_claims(|state| state.object(&marge()).is_some()),
        "the claims State answers the object the commit emitted"
    );
    writer.drain().await;
    server.stop().await;
}

/// **A call that carries no request id still seals what a writer emitted**, as a
/// batch of claims alone.
#[tokio::test]
async fn a_commit_with_no_request_id_seals_the_claims_alone() {
    let (_scratch, mut server, store, pool, writer) =
        store_with_homer("emission-claims-only").await;

    {
        let pool = pool.clone();
        writer
            .run(async move {
                let tx = pool.begin().await.unwrap();
                sql::emitted::emit(created()).unwrap();
                requests::commit(tx, &Clock::default(), || "{}".into())
                    .await
                    .unwrap();
            })
            .await;
    }

    let batches = writer
        .shared_log(&store)
        .read_from(Position(0), 10)
        .await
        .unwrap();
    assert_eq!(batches.len(), OPENED + 1);
    assert_eq!(batches[OPENED].members().len(), 1);
    let decoded = crate::claims_log::codec::decode(&batches[OPENED].members()[0]).unwrap();
    match decoded.payload {
        ClaimEvent::ObjectCreated { object, body } => {
            assert_eq!(object.0, "person:marge");
            assert_eq!(body.kind.0, "person");
            assert_eq!(body.name, "person:marge");
            assert_eq!(body.source, "operator");
        }
        other => panic!("the emitted creation is sealed: {other:?}"),
    }
    let seam = writer.seam().expect("the seam is open");
    let held = seam
        .read_claims(|state| state.object(&ObjectId("person:marge".into())).cloned())
        .expect("the created object reached State");
    assert_eq!(held.kind.0, "person");
    assert_eq!(held.name, "person:marge");
    assert_eq!(held.source, "operator");
    writer.drain().await;
    server.stop().await;
}

/// **A transaction that rolls back leaves its emitted events behind it**: the
/// next transaction of the same job seals only its own.
#[tokio::test]
async fn events_emitted_in_a_rolled_back_transaction_are_not_sealed_by_the_next() {
    let (_scratch, mut server, store, pool, writer) =
        store_with_homer("emission-rolled-back").await;

    {
        let pool = pool.clone();
        writer
            .run(async move {
                let tx = pool.begin().await.unwrap();
                sql::emitted::emit(created()).unwrap();
                tx.rollback().await.unwrap();
                Box::pin(request::within(
                    scope(),
                    request::armed(async {
                        let tx = pool.begin().await.unwrap();
                        requests::commit(tx, &Clock::default(), || "{}".into())
                            .await
                            .unwrap();
                    }),
                ))
                .await;
            })
            .await;
    }

    let batches = writer
        .shared_log(&store)
        .read_from(Position(0), 10)
        .await
        .unwrap();
    assert_eq!(batches.len(), OPENED + 1);
    assert_eq!(
        batches[OPENED].members().len(),
        1,
        "the ledger member alone: the rolled-back claims are gone"
    );
    writer.drain().await;
    server.stop().await;
}

/// **An emission outside a writer job fails**, and nothing is kept for a later
/// job to seal.
#[tokio::test]
async fn an_emission_outside_a_writer_job_is_refused() {
    assert!(sql::emitted::emit(created()).is_err());
}
