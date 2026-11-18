//! **How many statements the fold's full read sends the store.**
//!
//! The read behind `Folded::rebuild` must cost a number of statements that
//! follows the number of things, and not the number of claims a thing holds: a
//! store whose things carry more claims than the day before must not boot more
//! slowly per thing.

use std::io::Write as _;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, Memory, NewEntity, NewFact};
use std::sync::Arc;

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
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    let memory = jojobot_adapters::testing::writer_over(&pool).await;
    let ids: Vec<EntityId> = GREEK[..things]
        .iter()
        .map(|slug| EntityId(format!("thing:{slug}")))
        .collect();
    for (at, id) in ids.iter().enumerate() {
        let added = memory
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
            memory.capture(fact).await.expect("the claim is captured");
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

    assert!(
        few_claims > 0,
        "the read sent nothing, so the count measures nothing: {few_claims}"
    );
    // **The same things with eight times the claims send the same statements.**
    // The read is by thing, so a claim adds none: not one per claim (112 more
    // here) and not one more per thing (8 more here), either of which a bound
    // with room in it would let through.
    assert_eq!(
        many_claims, few_claims,
        "eight times the claims sent {many_claims} statements against {few_claims}"
    );
    assert!(
        many_claims <= 2 * half_the_things + 20,
        "twice the things sent {many_claims} statements against {half_the_things}"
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
