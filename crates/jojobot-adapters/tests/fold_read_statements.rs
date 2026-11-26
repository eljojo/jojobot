//! **How many statements the fold's full read sends the store.**
//!
//! The read behind `Folded::rebuild` sends none. The claims State answers what the
//! fold holds and the kinds it admits by are kind objects in that State, so neither
//! the number of things nor the number of claims a thing holds moves the count.

use std::io::Write as _;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, NewEntity, NewFact};
use std::sync::Arc;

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

const GREEK: [&str; 8] = [
    "alpha", "kappa", "omega", "sigma", "lambda", "rho", "tau", "psi",
];

/// The statements the server has answered so far, from its own counter.
async fn answered(pool: &sqlx::MySqlPool) -> i64 {
    let (_, count): (String, String) = sqlx::query_as("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(pool)
        .await
        .expect("the server counts its statements");
    count.parse().expect("a count")
}

/// **Open every connection the pool may hold, then give them back.** The server's
/// counter includes the statements a connection runs when it is opened, and the
/// read goes through the pool in parallel, so how many connections it opens
/// during the count depends on timing. With the pool full beforehand the read
/// opens none, and the count follows the read alone.
async fn fill_the_pool(pool: &sqlx::MySqlPool) {
    let mut held = Vec::new();
    for _ in 0..pool.options().get_max_connections() {
        held.push(pool.acquire().await.expect("a connection"));
    }
    drop(held);
}

/// **A database of `things` things with `claims` claims each, and the statements
/// one full read of it sends.** Every claim carries fields and a connection edge
/// to one of two things, so the read has pointers to resolve.
async fn statements_of_a_full_read(store: &Dolt, name: &str, things: usize, claims: usize) -> i64 {
    let pool = migrated_database(store, name).await.expect("a database");
    migrate::run(&pool).await.expect("the schema");
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    let ids: Vec<EntityId> = GREEK[..things]
        .iter()
        .map(|slug| EntityId(format!("thing:{slug}")))
        .collect();
    for (at, id) in ids.iter().enumerate() {
        let added = memory
            .writes
            .add_entity(NewEntity::new(
                id.clone(),
                GREEK[at].to_uppercase(),
                "fixture",
            ))
            .await
            .expect("the thing is added");
        let said = format!("{added:?}");
        added
            .written()
            .unwrap_or_else(|| panic!("nothing collides with it: {said}"));
    }
    for id in &ids {
        for claim in 0..claims {
            let target = ids[ids.len() - 1 - (claim % 2)].clone();
            let mut fact = NewFact::about(
                id.clone(),
                format!("claim number {claim}"),
                date(2026, 8, 1 + (claim % 27) as i8),
            );
            fact.edge = Some(Edge::new(EdgeShape::Connection, target));
            fact.fields.insert("note".into(), format!("n{claim}"));
            memory
                .writes
                .capture(fact)
                .await
                .expect("the claim is captured");
        }
    }
    let folded = Folded::new(Arc::new(DoltMemory::open(pool.clone())));
    fill_the_pool(&pool).await;
    let before = answered(&pool).await;
    folded.rebuild().await.expect("the image fills");
    let after = answered(&pool).await;
    // The counter read itself once.
    after - before - 1
}

/// **More claims on each thing add no statements per claim, and more things add
/// statements in proportion.** The first holds the things and varies the claims:
/// eight times the claims must not cost eight times the statements. The second
/// holds the claims and doubles the things.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_full_read_sends_statements_by_thing_and_not_by_claim() {
    let scratch = Scratch::new("fold-read-statements");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");

    let few_claims = statements_of_a_full_read(&store, "few_claims", 8, 2).await;
    let many_claims = statements_of_a_full_read(&store, "many_claims", 8, 16).await;
    let half_the_things = statements_of_a_full_read(&store, "half_things", 4, 16).await;
    writeln!(
        std::io::stdout(),
        "full-read statements: 8x2 {few_claims}, 8x16 {many_claims}, 4x16 {half_the_things}"
    )
    .expect("the measured counts are written");

    // **The read sends no statement, at any number of claims or things.** A read that
    // went back to the store for each claim would send 112 more here, and one that read
    // the kinds again would send some at every size.
    assert_eq!(few_claims, 0, "the full read of 8 things sent statements");
    assert_eq!(
        many_claims, few_claims,
        "eight times the claims sent {many_claims} statements against {few_claims}"
    );
    assert_eq!(
        half_the_things, few_claims,
        "half the things sent {half_the_things} statements against {few_claims}"
    );
    store.stop().await;
}

/// **The premise the count above rests on.** A connection the pool opens runs
/// statements the server counts, and a pool that is already full opens none. If
/// the first stopped being true the warm-up would be needless; if the second
/// did, the count would move with timing again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_the_pool_opens_is_counted_and_a_full_pool_opens_none() {
    let scratch = Scratch::new("fold-read-connections");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store.database("connections").await.expect("a database");

    let before = answered(&pool).await;
    fill_the_pool(&pool).await;
    let opened = answered(&pool).await - before - 1;
    assert!(
        opened >= 3,
        "the three connections the pool opened were not counted: {opened}"
    );

    let before = answered(&pool).await;
    fill_the_pool(&pool).await;
    let again = answered(&pool).await - before - 1;
    assert_eq!(again, 0, "a full pool opened a connection: {again}");
    store.stop().await;
}
