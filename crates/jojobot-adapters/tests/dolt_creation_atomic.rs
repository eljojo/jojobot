//! **A thing and its first claim are made in one batch, in the real store.**
//!
//! The shared contract case refuses before the batch opens, so it passes on a
//! store that creates the thing in one commit and the claim in a second. This
//! case fails the append of the claim's events from inside the batch, after the
//! thing's row is in it, and asserts the thing is not there afterwards and that
//! no table holds a row it did not hold before the call.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::served_state::ServedState;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact, Provenance};
use sqlx::MySqlPool;

#[derive(Clone)]
struct Store {
    writes: jojobot_domain::log::claims::Writes,
    reads: jojobot_domain::log::claims::Reads,
}

impl Store {
    fn of(folded: impl Into<Arc<ServedState>>) -> Self {
        let folded: Arc<ServedState> = folded.into();
        let writer = folded.writer();
        Self {
            writes: jojobot_domain::log::claims::Writes::over_log(
                writer.family_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(writer.serial()),
            reads: folded.reads(),
        }
    }
}

/// **How many rows each table of the database holds**, by table. It reads the
/// rows themselves, not the store's API: a read of a handle that is not on the
/// roster is refused or empty before any claim row is looked at, so it cannot say
/// whether a claim row was left behind.
async fn row_counts(pool: &MySqlPool) -> Vec<(String, i64)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = DATABASE() ORDER BY table_name",
    )
    .fetch_all(pool)
    .await
    .expect("the tables read");
    let mut counts = Vec::new();
    for table in tables {
        let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM `{table}`"
        )))
        .fetch_one(pool)
        .await
        .expect("the rows count");
        counts.push((table, n));
    }
    counts
}

#[tokio::test]
async fn a_first_claim_that_fails_inside_the_write_leaves_no_thing_behind() {
    let scratch = Scratch::new("creation-atomic");
    let server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "creationatomic")
        .await
        .expect("a database of its own");
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );

    let eta = EntityId("work:eta".to_string());
    let claim = |subject: &EntityId| {
        let mut fact = NewFact::about(subject.clone(), "the first claim", date(2026, 10, 7));
        fact.provenance = Provenance::Testimony;
        fact
    };

    // **The log's table is out of reach while the call runs.** The creation is
    // decided over the claims State, and its events are appended to the log in the
    // transaction that holds the thing's row, so the failure comes after the
    // thing's row is in the batch and every decision the call makes before that has
    // passed. Nothing the call is asked is wrong; the store fails it.
    let before = row_counts(&pool).await;
    sqlx::query("RENAME TABLE event_log TO event_log_away")
        .execute(&pool)
        .await
        .expect("the log's table is moved aside");
    let failed = memory
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(eta.clone(), "Eta", "contract-fixture"),
            claim(&eta),
        )
        .await;
    sqlx::query("RENAME TABLE event_log_away TO event_log")
        .execute(&pool)
        .await
        .expect("the log's table is put back");
    assert!(
        failed.is_err(),
        "the store failed the append of the claim's events, so the call fails: {failed:?}"
    );

    // **Every table holds the rows it held before the call**, counted from the
    // rows. A batch that rolled back the thing's row but left the claim's row (or
    // one a later step of the same write adds) keyed to its identity leaves a
    // count higher, behind a handle that no longer reads, which the roster and the
    // read below cannot see.
    assert_eq!(
        row_counts(&pool).await,
        before,
        "a claim that failed inside the batch left rows behind"
    );

    let roster = memory
        .reads
        .list_entities(None)
        .await
        .expect("the roster reads");
    assert!(
        roster.iter().all(|entity| entity.id != eta),
        "a claim that failed inside the batch left {eta} on the roster: {roster:?}"
    );
    assert!(
        memory
            .reads
            .recall(&eta)
            .await
            .map_or(true, |facts| facts.is_empty()),
        "a read of the handle finds a claim of the thing a failed batch made"
    );

    // **The same call, once the table is back, makes both**, so the miss above
    // is the failure and not a handle this store refuses.
    let (_, made) = memory
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(eta.clone(), "Eta", "contract-fixture"),
            claim(&eta),
        )
        .await
        .expect("the call is allowed once the store is whole")
        .written()
        .expect("nothing collides with it");
    assert!(
        memory
            .reads
            .list_entities(None)
            .await
            .expect("the roster reads")
            .iter()
            .any(|entity| entity.id == eta),
        "the thing is made when the claim's write lands"
    );
    // **The claim the call returned is stored**, read back through the store, so
    // a call that commits the thing and answers with a claim it did not persist
    // fails here.
    let stored = memory
        .reads
        .recall(&eta)
        .await
        .expect("the claim reads back");
    assert!(
        stored
            .iter()
            .any(|fact| fact.id == made.id && fact.content == "the first claim"),
        "the first claim the call returned is stored on the new thing: {stored:?}"
    );
}

/// **A first claim is stored as every claim is, whether or not the call carries a
/// job**: its content trimmed and blank details dropped, the same bytes the call
/// returns and a later read serves.
#[tokio::test]
async fn a_first_claim_under_a_job_is_stored_trimmed_as_without_one() {
    let scratch = Scratch::new("creation-trimmed");
    let server = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&server, "creationtrimmed")
        .await
        .expect("a database of its own");
    let memory = Store::of(
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
    );
    let theta = EntityId("work:theta".to_string());
    let mut claim = NewFact::about(theta.clone(), "  alpha  ", date(2026, 10, 7));
    claim.provenance = Provenance::Testimony;
    claim.details = Some("   ".to_string());
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    let (_, made) = Box::pin(jojobot_domain::log::claims::job::within(job, async {
        memory
            .writes
            .add_entity_with_first_claim(
                NewEntity::new(theta.clone(), "Theta", "contract-fixture"),
                claim,
            )
            .await
            .expect("the call is allowed")
            .written()
            .expect("nothing collides with it")
    }))
    .await;
    assert_eq!(made.content, "alpha", "the claim the call returns");
    assert_eq!(made.details, None, "blank details are dropped");
    let stored = memory
        .reads
        .recall(&theta)
        .await
        .expect("the claim reads back");
    assert!(
        stored
            .iter()
            .any(|fact| fact.id == made.id && fact.content == "alpha" && fact.details.is_none()),
        "the stored claim is trimmed: {stored:?}"
    );
}
