//! **What the real store treats as one id and as two ids does not depend on the
//! driver's connection collation.**
//!
//! The driver opens each connection with `SET NAMES`. One version named a
//! case-insensitive collation and the next names none, so a comparison that
//! touches no column would change with it. Every table in the store is
//! `utf8mb4_0900_bin`, which compares by case. These cases write ids that
//! differ only in case and read each back through the port that owns it: a
//! handle and a request id. Each read must answer for the id it was
//! given and for no other.

use jojobot_adapters::fold::Folded;

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::dolt::requests::DoltRequests;
use jojobot_adapters::testing::shared_database;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact, Provenance};
use jojobot_domain::request::{Request, RequestId, Requests, Scope, armed, digest_of, within};

#[derive(Clone)]
struct Store {
    folded: Arc<Folded>,
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<Folded>>) -> Store {
        Store::at(folded, jojobot_domain::clock::Clock::Real)
    }

    fn at(folded: impl Into<Arc<Folded>>, clock: jojobot_domain::clock::Clock) -> Store {
        let folded: Arc<Folded> = folded.into();
        let writer = folded.writer();
        Store {
            writes: jojobot_domain::log::claims::Writes::over_log(writer.write_port(), clock)
                .serialised_by(writer.serial()),
            reads: folded.reads(),
            folded,
        }
    }

    fn writer(&self) -> jojobot_adapters::writer::Writer {
        self.folded.writer()
    }
}

/// **A handle spelled with a capital is no handle, and it does not read the
/// thing the lower-case handle names.** A handle is `kind:slug` with a slug of
/// `[a-z0-9-]+`, so two handles never differ only in case and the store is never
/// asked for one. The read must refuse the capital spelling and must not answer
/// it with the lower-case thing, whichever collation the connection names. It
/// answers that it names nothing.
#[tokio::test]
async fn a_handle_spelled_with_a_capital_does_not_read_the_thing_the_lower_case_handle_names() {
    let pool = shared_database("id_case_handle")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );

    let lower = EntityId("thing:kettle".into());
    memory
        .writes
        .add_entity(NewEntity::new(lower.clone(), "Kettle", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let mut fact = NewFact::about(lower.clone(), "boils water", date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    memory
        .writes
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");

    let upper = EntityId("thing:KETTLE".into());
    assert_eq!(
        memory.reads.recall(&lower).await.expect("recall").len(),
        1,
        "the lower-case handle reads its claim"
    );
    match memory.reads.recall(&upper).await {
        Ok(found) => assert!(
            found.is_empty(),
            "the capital spelling must not read the lower-case thing's claims: {found:?}"
        ),
        Err(refused) => assert!(
            matches!(
                refused,
                jojobot_domain::memory::MemoryError::InvalidSubject(_)
                    | jojobot_domain::memory::MemoryError::UnknownEntity { .. }
            ),
            "the capital spelling names nothing: {refused:?}"
        ),
    }
    let created = memory
        .writes
        .add_entity(NewEntity::new(upper, "Teapot", "fixture"))
        .await;
    assert!(
        matches!(
            created,
            Err(jojobot_domain::memory::MemoryError::InvalidSubject(_))
        ),
        "a capital spelling cannot make a second thing: {created:?}"
    );
}

/// **Two request ids that differ only in case are two ids.** The ledger case
/// in `dolt_requests.rs` holds this over a capture; this holds it over the
/// lookup alone, so the three ids sit in one file.
#[tokio::test]
async fn request_ids_that_differ_only_in_case_are_two_in_the_real_ledger() {
    let pool = shared_database("id_case_request")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    let ledger = DoltRequests::new(pool.clone()).with_writer(memory.writer());
    let subject = EntityId("thing:kettle".into());
    memory
        .writes
        .add_entity(NewEntity::new(subject.clone(), "Kettle", "fixture"))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    memory
        .writes
        .add_entity(NewEntity::new(
            EntityId("bot:sigma".into()),
            "Sigma",
            "fixture",
        ))
        .await
        .expect("add")
        .written()
        .expect("not blocked");
    let request = |id: &str| Request {
        bot: EntityId("bot:sigma".into()),
        id: RequestId::parse(id).expect("a good id"),
        verb: "capture".to_string(),
        digest: digest_of("{}"),
    };
    let upper = request("Req-A");
    let lower = request("req-a");
    let mut fact = NewFact::about(subject, "boils water", date(2026, 9, 1));
    fact.provenance = Provenance::Testimony;
    let scope = Scope::new(upper.clone());
    within(Arc::clone(&scope), armed(memory.writes.capture(fact)))
        .await
        .expect("the write lands");
    assert!(scope.was_spent(), "the write spent its id");

    assert!(
        ledger
            .lookup(&upper.bot, &upper.id)
            .await
            .expect("reads")
            .is_some(),
        "the id that was spent is found by its own spelling"
    );
    assert!(
        ledger
            .lookup(&lower.bot, &lower.id)
            .await
            .expect("reads")
            .is_none(),
        "the other spelling is not found: it reads no row of the first"
    );
}
