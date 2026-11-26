//! **What a search costs the real store after a write.**
//!
//! A write re-reads the one document it touched, and the index is then current
//! with the store. A search that follows must not read the whole store to learn
//! that, and a change made past the application must still be found. The
//! instrument is the store's own statement log, counted per search.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::search::{IndexedMemory, Retrieval};
use jojobot_adapters::testing::{free_port, migrated_database};
use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use tracing_subscriber::layer::{Context, SubscriberExt};

/// **One case's count of the statements its own store logs.** The subscriber a case
/// installs is thread-local, and the counter it adds to belongs to that case alone:
/// a count shared by the cases of this binary would take a statement of one case
/// into the window of another when the harness runs them on two threads.
#[derive(Clone, Default)]
struct Counter(Arc<AtomicUsize>);

/// **The one statement the driver sends when it opens a connection**, which it
/// logs beside the statements of the code that asked for the connection. It is
/// the pool's and not the code's: the pool opens a connection when none is idle.
const SESSION_SETUP: &str = "SET sql_mode";

/// Reads the `summary` of a logged statement.
struct Summary(String);

impl tracing::field::Visit for Summary {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "summary" {
            self.0 = format!("{value:?}").trim_matches('"').to_string();
        }
    }
}

/// Counts the statements the store's driver logs, one event each, **except the
/// session setup of a connection the pool opened**.
struct CountStatements(Arc<AtomicUsize>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CountStatements {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" {
            return;
        }
        let mut summary = Summary(String::new());
        event.record(&mut summary);
        if !summary.0.starts_with(SESSION_SETUP) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

use jojobot_adapters::testing::Scratch;

impl Counter {
    /// Count this thread's statements into this counter until the guard drops.
    fn install(&self) -> tracing::subscriber::DefaultGuard {
        tracing::subscriber::set_default(
            tracing_subscriber::registry().with(CountStatements(Arc::clone(&self.0))),
        )
    }

    /// How many statements `run` cost.
    async fn counted<T>(&self, run: impl std::future::Future<Output = T>) -> (T, usize) {
        let before = self.0.load(Ordering::SeqCst);
        let out = run.await;
        (out, self.0.load(Ordering::SeqCst) - before)
    }
}

fn names(hits: &[Hit], who: &EntityId) -> bool {
    hits.iter().any(|hit| match hit {
        Hit::Entity { entity, .. } => &entity.id == who,
        Hit::Fact { subject, .. } => &subject.id == who,
        _ => false,
    })
}

/// **A connection the pool opens inside the window is not a statement of the
/// code under count.** The pool opens a connection when none is idle, and the
/// one the previous call released is returned to the pool by a task that a loaded
/// machine runs late. The new connection's session setup is logged beside the
/// statements, and counting it made a search that opened one cost one more than
/// the search before it. The case opens a connection inside the window on
/// purpose and asks for the one statement it sent.
#[tokio::test]
async fn opening_a_connection_inside_the_window_adds_nothing_to_the_count() {
    let scratch = Scratch(jojobot_adapters::testing::scratch_path(
        "jojobot-after-a-write-count",
    ));
    std::fs::create_dir_all(&scratch.0).expect("a scratch directory");
    let port = free_port();
    let mut store = Dolt::start(&scratch.0, port)
        .await
        .expect("the store comes up");
    let counter = Counter::default();
    let _counting = counter.install();

    // A pool of its own has no connection yet, so its first statement opens one.
    let fresh = sqlx::mysql::MySqlPoolOptions::new()
        .max_connections(1)
        .connect_lazy(&format!("mysql://root@127.0.0.1:{port}/jojobot"))
        .expect("a pool of its own");
    let (answer, statements) = counter
        .counted(async {
            sqlx::query_scalar::<_, i64>("SELECT 1")
                .fetch_one(&fresh)
                .await
        })
        .await;
    assert_eq!(answer.expect("the statement runs"), 1);
    assert_eq!(
        statements, 1,
        "the statement is counted and the connection it opened is not"
    );

    // **Another case's counter is its own.** A statement counted into it is not in the
    // window of this one, as it would be if the counters were one.
    let other = Counter::default();
    let ((), mine) = counter
        .counted(async {
            let _theirs = other.install();
            let (answer, theirs) = other
                .counted(async {
                    sqlx::query_scalar::<_, i64>("SELECT 1")
                        .fetch_one(&fresh)
                        .await
                })
                .await;
            assert_eq!(answer.expect("the statement runs"), 1);
            assert_eq!(theirs, 1, "the other counter counts its own statement");
        })
        .await;
    assert_eq!(mine, 0, "a statement of another counter is not this one's");
    store.stop().await;
}

#[tokio::test]
async fn a_search_after_a_write_costs_what_a_search_after_none_costs() {
    let scratch = Scratch(jojobot_adapters::testing::scratch_path(
        "jojobot-after-a-write",
    ));
    std::fs::create_dir_all(&scratch.0).expect("a scratch directory");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "afterawrite")
        .await
        .expect("a database of its own");
    jojobot_adapters::testing::TestStore::open(&pool).await;

    // The sink the store installs is global and quiet; the count is this case's own
    // counter, installed on the thread the whole case runs on.
    let counter = Counter::default();
    let _counting = counter.install();

    let indexed = Arc::new(
        IndexedMemory::new(Arc::new(DoltMemory::open(pool.clone()).journaled()))
            .expect("the search index opens"),
    );
    jojobot_adapters::testing::open_seam(&indexed.writer(), &pool).await;
    indexed.state().rebuild().await.expect("the fold loads");
    indexed.rebuild().await.expect("the boot scan reads");
    let writer = indexed.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);

    let bart = EntityId::person("person:bart");
    let milhouse = EntityId::person("person:milhouse");
    for (id, name) in [(&bart, "Bart"), (&milhouse, "Milhouse")] {
        writes
            .add_entity(NewEntity::new(id.clone(), name, "contract-fixture"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }

    // One search to settle, then one with nothing written between: the price of
    // a search that finds the store unchanged.
    retrieval
        .search(&SearchQuery::text("Bart"))
        .await
        .expect("search ok");
    let (idle_hits, idle) = counter
        .counted(retrieval.search(&SearchQuery::text("Bart")))
        .await;
    assert!(names(&idle_hits.expect("search ok"), &bart));
    assert_eq!(
        idle, 0,
        "a search that finds the fold unchanged reads nothing: {idle}"
    );

    // A write, then the search that follows it.
    writes
        .capture(NewFact::about(
            bart.clone(),
            "keeps a lasagna in the cellar",
            date(2026, 7, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides with it");
    let (after_hits, after_a_write) = counter
        .counted(retrieval.search(&SearchQuery::text("lasagna")))
        .await;
    assert!(
        names(&after_hits.expect("search ok"), &bart),
        "the claim just written is found"
    );
    assert_eq!(
        after_a_write, idle,
        "a search after a write costs what a search after none costs"
    );

    // A row edited by hand past the process is not seen: the fold serves what the
    // log holds, and the process is the store's only writer (decision 292).
    store.stop().await;
}

/// **A search made while the memory rail is uncertain says the answer may be behind.** A
/// commit whose outcome is unknown may have landed what the claims State does not hold,
/// and the State serves every thing now: a role and a merged thing are no longer sent to
/// the store. What the answer is missing is then the State's, and the answer says so
/// (rule 130) beside the hits it found. **Paired**: the same search before the rail was
/// uncertain, and the same search once the fence recovers it, is whole.
#[tokio::test]
async fn a_search_while_the_memory_rail_is_uncertain_says_the_answer_may_be_behind() {
    use jojobot_domain::memory::search::{Behind, Coverage};

    let scratch = Scratch(jojobot_adapters::testing::scratch_path(
        "jojobot-uncertain-search",
    ));
    std::fs::create_dir_all(&scratch.0).expect("a scratch directory");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = migrated_database(&store, "uncertainsearch")
        .await
        .expect("a database of its own");
    jojobot_adapters::testing::legacy::import_claims_now(&pool).await;
    let indexed = Arc::new(
        IndexedMemory::new(Arc::new(DoltMemory::open(pool.clone()).journaled()))
            .expect("the search index opens"),
    );
    jojobot_adapters::testing::open_seam(&indexed.writer(), &pool).await;
    indexed.state().rebuild().await.expect("the fold loads");
    indexed.rebuild().await.expect("the boot scan reads");
    let writer = indexed.writer();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        writer.write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(writer.serial());
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);

    // A role under a bot, and a thing folded into another: the two the fold used to
    // send to the store.
    let (bot, role) = (
        EntityId("bot:contract-lease-holder".into()),
        EntityId("role:contract-lease-version".into()),
    );
    let (bart, milhouse) = (
        EntityId::person("person:bart"),
        EntityId::person("person:milhouse"),
    );
    for new in [
        NewEntity::new(bot.clone(), "Contract Lease Holder", "contract-fixture"),
        NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), "lease-version", "contract-fixture")
        },
        NewEntity::new(bart.clone(), "Bart", "contract-fixture"),
        NewEntity::new(milhouse.clone(), "Milhouse", "contract-fixture"),
    ] {
        writes
            .add_entity(new)
            .await
            .expect("add_entity ok")
            .written()
            .expect("nothing collides with it");
    }
    writes
        .capture(NewFact::about(
            milhouse.clone(),
            "keeps a lasagna in the cellar",
            date(2026, 7, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides with it");
    writes
        .merge(
            &bart,
            &milhouse,
            Some("filed twice"),
            date(2026, 7, 2),
            &bot,
            None,
        )
        .await
        .expect("the merge lands");
    let found = retrieval
        .search(&SearchQuery::text("lasagna"))
        .await
        .expect("search ok");
    assert!(names(&found, &milhouse), "the merged survivor is found");
    assert_eq!(
        retrieval.memory_coverage(),
        Coverage::Loaded,
        "the answer is whole while the rail is sure"
    );

    indexed.state().writer().mark_uncertain("memory");
    let found = retrieval
        .search(&SearchQuery::text("lasagna"))
        .await
        .expect("search ok");
    assert!(
        names(&found, &milhouse),
        "the State still answers for the merged survivor"
    );
    assert_eq!(
        retrieval.memory_coverage(),
        Coverage::Partial(Behind::Stale),
        "the answer says it may be behind while the rail is uncertain"
    );

    store.stop().await;
}
