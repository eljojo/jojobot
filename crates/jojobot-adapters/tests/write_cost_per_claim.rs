//! **What a capture costs for each claim its subject holds and for each thing
//! that shares a name with it.**
//!
//! After a claim write the fold used to ask the store for the claims of every
//! thing that named the same targets as the subject, so a capture on a thing whose
//! claims name an owner cost the claims of every thing with that owner. The fold
//! now patches its lists from the subject's own documents.
//!
//! Two cases. The first counts the statements of a capture through the fold, on a
//! store of 64 other things that name one owner, for a thing of no claims and
//! for a thing of 48. It prints the table in the boundary log. The second holds
//! the patched lists to a full ask of the store after each kind of claim write.

use std::io::Write as _;
use std::sync::Arc;
use std::time::Instant;

use jiff::civil::date;
use jojobot_adapters::dolt::Dolt;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::fold::Folded;
use jojobot_adapters::search::IndexedMemory;
use jojobot_adapters::testing::{Scratch, free_port, migrated_database};
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, Fact, FactPatch, FactStatus, Guarded, NewEntity, NewFact,
    Provenance, guard,
};

const CLAIMS: usize = 48;
/// Other things the store holds, each with a few claims. A cost that follows the
/// store shows as a count that grows with them: the old fold sent about thirteen
/// statements for each, so 128 of them put it past the bound below by a wide margin,
/// and a cost of one statement for each thing (127 + 128) is past it too. Seeding
/// them one write at a time stays under a minute.
const BACKGROUND: usize = 128;
/// How many more statements a capture on the thing of 48 claims may send than a
/// capture on the thing of none. A capture inside a job refreshes the thing's
/// document from the claims State, which sends no statement for its claims, so
/// the thing of 48 sends as few as the thing of none (11 each, once a capture
/// the count does not read has taken the cold one). A refresh that reads the thing's
/// claims back from the store sends about a hundred more.
const MORE_STATEMENTS_PER_THING_OF_48: i64 = 10;
/// The most statements one capture through the fold may send, whoever else names
/// the owner it names. A capture inside a job is the insert and a few reads: 24
/// statements cold and 11 after. Reading the thing's claims back from the store
/// sent about 130, and reading the claims of every other thing with that owner
/// sent more than ten thousand.
const MOST_STATEMENTS_FOR_ONE_CAPTURE: i64 = 40;

/// A claim body of the length the build bots' big items carry.
fn body(n: usize, version: usize) -> String {
    let sentence = format!(
        "Slice {n} version {version} states what is built, why it is shaped so, and what it leaves out. "
    );
    sentence.repeat(25)
}

/// The statements the server has executed so far, from its own counter.
async fn statements_run(pool: &sqlx::MySqlPool) -> i64 {
    use sqlx::Row;
    let row = sqlx::query("SHOW GLOBAL STATUS LIKE 'Questions'")
        .fetch_one(pool)
        .await
        .expect("the server counts its statements");
    row.try_get::<String, _>("Value")
        .expect("the counter has a value")
        .parse()
        .expect("the counter is a number")
}

/// The statements and the milliseconds a write took, the counter's own question
/// excluded.
async fn measured(
    pool: &sqlx::MySqlPool,
    work: impl std::future::Future<Output = Fact>,
) -> (i64, u128) {
    let before = statements_run(pool).await;
    let began = Instant::now();
    work.await;
    let millis = began.elapsed().as_millis();
    (statements_run(pool).await - before - 1, millis)
}

/// A store with the kinds seeded, behind the pool the counter reads.
async fn store_of(store: &Dolt, name: &str) -> (Folded, sqlx::MySqlPool) {
    let pool = migrated_database(store, name)
        .await
        .expect("a database of this case's own");
    migrate::run(&pool).await.expect("the schema");
    (
        jojobot_adapters::testing::TestStore::open(&pool)
            .await
            .into_folded(),
        pool,
    )
}

/// Add a thing, overriding the near-miss screen when things of one family share
/// words.
async fn add(memory: &jojobot_domain::log::claims::Writes, new: NewEntity) {
    match memory.add_entity(new.clone()).await.expect("add") {
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            memory
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add again")
                .written()
                .expect("not blocked twice");
        }
        other => {
            other.written().expect("written");
        }
    }
}

/// The bot every write is made as.
fn caller() -> EntityId {
    EntityId("bot:sigma".into())
}

/// A capture that must land.
async fn put(memory: &jojobot_domain::log::claims::Writes, mut fact: NewFact) -> Fact {
    fact.sets = fact.fields.keys().cloned().collect();
    let landed = memory.capture(fact).await.expect("the capture lands");
    let said = format!("{landed:?}");
    landed
        .written()
        .unwrap_or_else(|| panic!("blocked: {}", said.chars().take(400).collect::<String>()))
}

/// A claim of `thing` naming `owner`, as the build bots' work items do.
fn claim(thing: &EntityId, owner: &EntityId, n: usize, anchor: Option<&EntityId>) -> NewFact {
    NewFact {
        details: Some(body(n, 0)),
        edge: anchor.filter(|_| n.is_multiple_of(4)).map(|anchor| Edge {
            shape: EdgeShape::Connection,
            object: anchor.clone(),
        }),
        fields: [
            (format!("key_{}", n % 6), format!("value {n}")),
            ("status".to_string(), "now".to_string()),
            ("owner".to_string(), owner.as_str().to_string()),
        ]
        .into_iter()
        .collect(),
        ..NewFact::about(thing.clone(), body(n, 0), date(2026, 10, 1))
    }
}

/// **A capture through the fold sends a bounded number of statements, and a few
/// more for a thing of 48 claims than for a thing of none, however many other
/// things name the same owner.**
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_capture_through_the_fold_costs_no_more_for_a_thing_of_48_claims() {
    let scratch = Scratch::new("write-cost");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let (seed, counter) = store_of(&store, "writecost").await;
    let memory_store = jojobot_domain::log::claims::Writes::over_log(
        seed.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(seed.writer().serial());
    let owner = EntityId("bot:assistant".into());
    let anchor = EntityId("topic:write-cost-anchor".into());
    let empty = EntityId("work:write-cost-empty".into());
    let wide = EntityId("work:write-cost-wide".into());
    for (id, name) in [
        (&owner, "Assistant"),
        (&anchor, "Cost anchor"),
        (&empty, "Bare notebook"),
        (&wide, "Wide ledger"),
    ] {
        add(
            &memory_store,
            NewEntity::new(id.clone(), name, "cost-fixture"),
        )
        .await;
    }
    for n in 0..BACKGROUND {
        let id = EntityId(format!("work:write-cost-bg-{n}"));
        add(
            &memory_store,
            NewEntity::new(
                id.clone(),
                format!("Background piece {n} of the cost fixture"),
                "cost-fixture",
            ),
        )
        .await;
        for c in 0..3 {
            put(&memory_store, claim(&id, &owner, c, None)).await;
        }
    }
    for n in 0..CLAIMS {
        put(&memory_store, claim(&wide, &owner, n, Some(&anchor))).await;
    }

    // The stack the server serves through, store to index: a restart over the log the seeding
    // wrote. The seeding store lets go of the log first, because one writer holds a log at a
    // time, and the new store opens its ledgers on the log that is already begun.
    drop(memory_store);
    drop(seed);
    let supplied = Provisions::new(Vec::new());
    let provisioned: Arc<DoltMemory> = Arc::new(
        DoltMemory::open(counter.clone())
            .journaled()
            .knowing(supplied),
    );
    let folded = Arc::new(
        jojobot_adapters::testing::TestStore::over_begun_log(&counter, provisioned)
            .await
            .into_folded(),
    );
    folded.rebuild().await.expect("the image fills");
    let indexed = Arc::new(
        IndexedMemory::over_reads(folded.reads(), folded.writer()).expect("the search index opens"),
    );
    indexed.rebuild().await.expect("the boot scan reads");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());

    // **The first capture of a run is the cold one** (24 statements against 11), so
    // each layer takes one the count does not read. Without it the thing of none
    // is the cold capture and the thing of 48 the warm one, and the relative bound
    // below has thirteen statements of slack it was never meant to give.
    for layer in [writes.clone(), writes.clone()] {
        jojobot_domain::log::claims::job::within(
            jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator),
            put(&layer, claim(&anchor, &owner, 2000, None)),
        )
        .await;
    }

    let mut counted = Vec::new();
    for (label, thing) in [("0 claims", &empty), ("48 claims", &wide)] {
        for (layer_name, layer) in [
            ("fold", writes.clone()),
            ("fold+mention+index", writes.clone()),
        ] {
            // **A capture the server serves carries a job from the verb layer**, and a
            // capture with none is a row write that emits no claims event, which the
            // State the fold refreshes from never learns of. So the capture runs
            // inside one, and the count is the cost of the refresh it reaches.
            let (statements, millis) = measured(
                &counter,
                jojobot_domain::log::claims::job::within(
                    jojobot_domain::log::claims::job::test_job(
                        &jojobot_domain::actor::Actor::Operator,
                    ),
                    put(&layer, claim(thing, &owner, 1000, None)),
                ),
            )
            .await;
            writeln!(
                std::io::stdout(),
                "{label:<10} via {layer_name:<20} {statements:>6} statements {millis:>7} ms"
            )
            .expect("the measured count is written");
            if layer_name == "fold" {
                counted.push(statements);
            }
        }
    }
    let (of_none, of_48) = (counted[0], counted[1]);
    assert!(
        of_none > 0,
        "the capture sent nothing, so the count measures nothing: {of_none}"
    );
    // **The cost must not follow the other things that name the owner.** Both
    // subjects name it, so the difference between them says nothing about that:
    // the bound on one capture does.
    for (label, sent) in [("none", of_none), ("48", of_48)] {
        assert!(
            sent <= MOST_STATEMENTS_FOR_ONE_CAPTURE,
            "a capture on a thing of {label} claims sent {sent} statements, with {BACKGROUND} \
             other things naming the same owner"
        );
    }
    assert!(
        of_48 <= of_none + MORE_STATEMENTS_PER_THING_OF_48,
        "a capture on a thing of 48 claims sent {of_48} statements against {of_none} on a thing \
         of none, with {BACKGROUND} other things naming the same owner"
    );
    store.stop().await;
}

/// **The fold's list of who points at a name equals a full ask of the claims State
/// after each kind of claim write on a subject that names it.** The writes: a capture,
/// an edit that moves the claim off the name, an edit that puts it back, an archive,
/// and a retraction. The two lists are compared as they come, unsorted: the order
/// is the domain's (`referring_holder_order`), and both obey it. Each claim is
/// compared whole, so a stale field fails as a wrong id does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_fold_lists_who_points_at_a_name_as_a_full_ask_does_after_each_claim_write() {
    let scratch = Scratch::new("write-cost-differential");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let (bare, _pool) = store_of(&store, "writecostdiff").await;
    let writes = jojobot_domain::log::claims::Writes::over_log(
        bare.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(bare.writer().serial());
    let owner = EntityId("bot:assistant".into());
    let other = EntityId("bot:delta".into());
    let subject = EntityId("work:write-cost-subject".into());
    let sibling = EntityId("work:write-cost-sibling".into());
    for (id, name) in [
        (&owner, "Assistant"),
        (&other, "Delta"),
        (&subject, "Subject ledger"),
        (&sibling, "Sibling ledger"),
    ] {
        add_log(&writes, NewEntity::new(id.clone(), name, "cost-fixture")).await;
    }
    // Another thing names the owner too, so a patch that dropped the other
    // holders would show.
    put_log(&writes, claim(&sibling, &owner, 0, None)).await;
    let first = put_log(&writes, claim(&subject, &owner, 1, None)).await;

    let folded = Arc::new(bare);
    folded.rebuild().await.expect("the image fills");

    // **The full ask is a scan of every thing's claims**, each read through the
    // Reads handle and kept when it names the owner by its `owner` key, whatever its
    // status, as the list the store gave: no list the fold keeps is consulted, so it
    // cannot agree with itself.
    let held = async |when: &str| {
        for name in [&owner, &other] {
            let patched = folded
                .reads()
                .referring_to(name)
                .await
                .expect("the fold answers");
            let mut asked: Vec<jojobot_domain::memory::Fact> = Vec::new();
            for thing in [&owner, &other, &subject, &sibling] {
                for fact in folded
                    .reads()
                    .recall(thing)
                    .await
                    .expect("the State answers")
                {
                    if fact.fields.get("owner").map(String::as_str) == Some(name.as_str()) {
                        asked.push(fact);
                    }
                }
            }
            // The domain's order, written here and not taken from the domain: holders
            // ascending by the key their records are filed under, which is a badge once a
            // thing has one and not its handle, and each holder's claims as it serves them.
            // The sort is stable, so the order within a holder is kept.
            let mut filed_under = std::collections::BTreeMap::new();
            for fact in &asked {
                let key = folded
                    .reads()
                    .at(|state| {
                        let object = state
                            .resolve(fact.home.as_str())
                            .expect("the holder is held");
                        jojobot_domain::log::claims::patch_write::storage_key_in(state, object)
                            .to_string()
                    })
                    .expect("the holder key reads");
                filed_under.insert(fact.home.to_string(), key);
            }
            asked.sort_by(|a, b| filed_under[a.home.as_str()].cmp(&filed_under[b.home.as_str()]));
            assert_eq!(
                format!("{patched:?}"),
                format!("{asked:?}"),
                "{when}: who points at {name} differs between the fold and a full ask"
            );
        }
    };
    held("after the fill").await;
    // **The comparison is not between two empty lists**: both claims of the fixture
    // name the owner, so a list that is empty after the fill is a lost write.
    assert_eq!(
        folded
            .reads()
            .referring_to(&owner)
            .await
            .expect("the State answers")
            .len(),
        2,
        "the two claims that name the owner are listed after the fill"
    );

    // **A capture the server serves carries a job from the verb layer**, and a
    // capture with none is a row write that emits no claims event, which the State
    // the fold refreshes from never learns of. So the capture runs inside one.
    let second = jojobot_domain::log::claims::job::within(
        jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator),
        put_log(&writes, claim(&subject, &owner, 2, None)),
    )
    .await;
    held("after a capture").await;

    // The claim stops naming the owner and names the other bot.
    let moved = writes
        .update_fact(
            &second.address(),
            FactPatch {
                sets: ["owner".to_string()].into_iter().collect(),
                fields: [("owner".to_string(), other.as_str().to_string())]
                    .into_iter()
                    .collect(),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &caller(),
        )
        .await
        .expect("the edit lands");
    assert!(moved.written().is_some(), "the edit was blocked");
    held("after an edit that moves the claim to another name").await;

    writes
        .update_fact(
            &second.address(),
            FactPatch {
                sets: ["owner".to_string()].into_iter().collect(),
                fields: [("owner".to_string(), owner.as_str().to_string())]
                    .into_iter()
                    .collect(),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &caller(),
        )
        .await
        .expect("the edit lands")
        .written()
        .expect("not blocked");
    held("after an edit that puts it back").await;

    writes
        .update_fact(
            &first.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &caller(),
        )
        .await
        .expect("the archive lands")
        .written()
        .expect("not blocked");
    held("after an archive").await;

    writes
        .retract(
            &second.address(),
            Some("a fixture taken back"),
            date(2026, 10, 2),
            &caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    held("after a retraction").await;

    store.stop().await;
}

async fn add_log(memory: &jojobot_domain::log::claims::Writes, new: NewEntity) {
    match memory.add_entity(new.clone()).await.expect("add") {
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            memory
                .add_entity(NewEntity {
                    override_token: Some(guard::override_token(&attempted, &candidates)),
                    override_reason: Some("a fixture of the same family".into()),
                    ..new
                })
                .await
                .expect("add again")
                .written()
                .expect("not blocked twice");
        }
        other => {
            other.written().expect("written");
        }
    }
}

async fn put_log(memory: &jojobot_domain::log::claims::Writes, mut fact: NewFact) -> Fact {
    fact.sets = fact.fields.keys().cloned().collect();
    let landed = memory.capture(fact).await.expect("the capture lands");
    let said = format!("{landed:?}");
    landed
        .written()
        .unwrap_or_else(|| panic!("blocked: {}", said.chars().take(400).collect::<String>()))
}
