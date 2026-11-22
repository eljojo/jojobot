use super::*;
use crate::dolt::tests::free_port;
use crate::dolt::{Dolt, migrate};
use crate::testing::{Scratch, shared_database};
use jiff::civil::date;
use jojobot_domain::memory::{FactPatch, NewEntity, NewFact};

mod current_handle;
mod held_kinds;
mod merge_numbering;

/// Legacy writes with no bot recover their run's writer exactly as the import does.
#[tokio::test]
async fn legacy_claim_readers_use_the_imports_run_selector() {
    use jojobot_domain::memory::{Edge, EdgeShape};
    let pool = shared_database("legacyselector")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("kinds");
    for (handle, name) in [
        ("bot:bart", "Bart"),
        ("bot:marge", "Marge"),
        ("thread:alpha", "Alpha"),
    ] {
        memory
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "case"))
            .await
            .expect("added")
            .written()
            .expect("allowed");
    }
    let bart = EntityId("bot:bart".into());
    let thread = EntityId("thread:alpha".into());
    let thought = memory
        .capture(NewFact {
            session: Some("run-alpha".into()),
            edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
            ..NewFact::about(bart.clone(), "follows alpha", date(2026, 10, 1))
        })
        .await
        .expect("capture")
        .written()
        .expect("allowed");
    memory
        .capture(NewFact {
            session: Some("run-alpha".into()),
            ..NewFact::about(thread.clone(), "alpha note", date(2026, 10, 1))
        })
        .await
        .expect("capture")
        .written()
        .expect("allowed");
    // Older writes carry only the run; its rows are the remaining origin.
    sqlx::query("UPDATE fact_write SET bot = NULL")
        .execute(&pool)
        .await
        .expect("legacy writes");
    for (id, bot) in [("alpha", "bot:bart"), ("beta", "bot:marge")] {
        sqlx::query("INSERT INTO session (id, sid, bot, focus, started_at, state) VALUES (?, 'run-alpha', ?, 'writing', '2026-10-01T00:00:00Z', 'wrapped')")
            .bind(id).bind(bot).execute(&pool).await.expect("session row");
    }
    let key = dolt
        .resolve(&mut pool.begin().await.expect("tx"), &bart)
        .await
        .expect("resolve")
        .expect("bot")
        .0;
    for (beta_run, state, alpha_time, beta_time, expected) in [
        (
            None,
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:bart",
        ),
        (
            Some("run-alpha"),
            "active",
            "2026-10-02T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:marge",
        ),
        (
            Some("run-alpha"),
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-02T00:00:00Z",
            "bot:marge",
        ),
        (
            Some("run-alpha"),
            "wrapped",
            "2026-10-01T00:00:00Z",
            "2026-10-01T00:00:00Z",
            "bot:bart",
        ),
    ] {
        sqlx::query("UPDATE session SET started_at = ? WHERE id = 'alpha'")
            .bind(alpha_time)
            .execute(&pool)
            .await
            .expect("alpha time");
        sqlx::query("UPDATE session SET sid = ?, state = ?, started_at = ? WHERE id = 'beta'")
            .bind(beta_run)
            .bind(state)
            .bind(beta_time)
            .execute(&pool)
            .await
            .expect("beta order");
        let imported = dolt.import_rows().await.expect("import rows");
        let imported_bot = imported
            .rows
            .facts
            .iter()
            .find(|fact| fact.local == thought.id.as_str() && fact.home.0 == key.as_str())
            .expect("imported thought")
            .writes[0]
            .run_bot
            .clone()
            .expect("run bot");
        assert_eq!(imported_bot.as_str(), expected, "the selector value table");
        let other = expected != bart.as_str();
        let mut tx = pool.begin().await.expect("tx");
        assert_eq!(
            dolt.another_bots_claim(&mut tx, &key, &thought.id, &key)
                .await
                .expect("single reader"),
            other,
            "single reader: {state}, {alpha_time}, {beta_time}"
        );
        assert_eq!(
            dolt.fill_writers_in(&mut tx, &thread)
                .await
                .expect("thread writers"),
            vec![EntityId(expected.into())],
            "thread reader"
        );
        tx.rollback().await.expect("rollback");
        let recalled = dolt.recall(&bart).await.expect("assembled claims");
        assert_eq!(
            recalled
                .iter()
                .find(|fact| fact.id == thought.id)
                .expect("thought")
                .written_by_another,
            other,
            "batched reader"
        );
    }
}

/// 🚨 **The substrate and the claim's own row answer the same thing**, on a
/// claim written once and on a claim corrected twice.
///
/// ⛔️ **This is what makes the switch that follows a no-op rather than a
/// leap.** The projection lands before anything reads it precisely so the
/// two can be held against each other first: a store where they disagree is
/// one where moving the reads changes answers, and nobody would know which
/// answers.
///
/// **Both shapes, because they fail differently.** A claim with one write
/// is the case the backfill produces and the commonest thing in the store;
/// a claim with three is the case the projection exists for, and a
/// projection that took the OLDEST write would pass the first and fail the
/// second.
#[tokio::test]
async fn the_projection_and_the_row_agree() {
    let pool = shared_database("projection")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let begun = crate::testing::TestStore::open(&pool).await;
    let memory = (*begun.store).clone();
    let served = begun.into_folded();

    let subject = EntityId::person("person:contract-projected");
    served
        .add_entity(NewEntity::new(
            subject.clone(),
            "Projected",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let once = served
        .capture(NewFact::about(
            subject.clone(),
            "written once and left alone",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let corrected = served
        .capture(NewFact::about(
            subject.clone(),
            "first thing said",
            date(2026, 8, 10),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    for said in ["second thing said", "third thing said"] {
        served
            .update_fact(
                &corrected.address(),
                FactPatch {
                    content: Some(said.into()),
                    provenance: Some(Provenance::Inference),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("update_fact ok")
            .written()
            .expect("the guard waves it through");
    }

    let mut tx = pool.begin().await.expect("a transaction");
    // **Both these low-level readers want the storage key**, not the
    // handle a caller sees — resolved here for the same reason every
    // other lookup at this level resolves one first.
    let (key, _) = memory
        .resolve(&mut tx, &subject)
        .await
        .expect("resolve ok")
        .expect("the subject exists");
    let off_the_row = memory.facts_of(&mut tx, &key).await.expect("the rows read");
    let projected = memory
        .facts_projected(&mut tx, &key)
        .await
        .expect("the substrate projects");
    assert_eq!(
        projected, off_the_row,
        "the substrate and the row disagree, so moving the reads would change answers",
    );

    let one = memory
        .fact_projected(&mut tx, &FactAddress::new(key.clone(), once.id.clone()))
        .await
        .expect("the substrate projects one");
    assert_eq!(
        one.as_ref().map(|f| f.content.as_str()),
        Some("written once and left alone"),
        "a claim with one write did not project as itself",
    );
    let many = memory
        .fact_projected(
            &mut tx,
            &FactAddress::new(key.clone(), corrected.id.clone()),
        )
        .await
        .expect("the substrate projects one");
    assert_eq!(
        many.as_ref().map(|f| f.content.as_str()),
        Some("third thing said"),
        "the projection took a write that is not the newest",
    );
    tx.commit().await.expect("the read commits");
}

/// 🚨 **A claim written thousands of times is read by its address in time
/// that follows its writes, not their square.**
///
/// A role holder renews its lease on every write, so one claim collects a write
/// per call, and every renewal reads it back. The statements that picked a
/// claim's newest write asked for it with a `MAX` correlated to each row, which
/// the store evaluated once per write the claim has: 2.5 s at 2,000 writes. No
/// case read a claim with more than a few writes, so nothing noticed.
///
/// The writes are seeded by one bulk insert, because making them through the
/// verbs would take as long as the defect. The newest carries the only
/// `written_at`, so a read that picked an older write also answers wrong, and
/// the bound is two seconds against milliseconds, wide enough for a loaded
/// machine and well under what the correlated statements take.
#[tokio::test]
async fn a_claim_written_thousands_of_times_is_read_by_its_address_in_linear_time() {
    const WRITES: usize = 3000;
    let pool = shared_database("hotclaim")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    let subject = EntityId::person("person:milhouse");
    memory
        .add_entity(NewEntity::new(
            subject.clone(),
            "Milhouse",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let claim = memory
        .capture(NewFact::about(
            subject.clone(),
            "write 1",
            date(2026, 10, 7),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");

    let mut tx = pool.begin().await.expect("a transaction");
    let (key, _) = dolt
        .resolve(&mut tx, &subject)
        .await
        .expect("resolve ok")
        .expect("the subject exists");
    let mut batch: Vec<String> = Vec::new();
    for ordinal in 2..=WRITES {
        let written_at = if ordinal == WRITES {
            "'2026-10-07T12:00:00Z'"
        } else {
            "NULL"
        };
        batch.push(format!(
            "('{}','{}',{ordinal},'write {ordinal}','inference','active','2026-10-07',{written_at})",
            key.as_str(),
            claim.id.as_str()
        ));
        if batch.len() == 500 || ordinal == WRITES {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, \
                 recorded_at, written_at) VALUES {}",
                batch.join(",")
            )))
            .execute(&mut *tx)
            .await
            .expect("the writes are seeded");
            batch.clear();
        }
    }

    let address = FactAddress::new(key.clone(), claim.id.clone());
    let started = std::time::Instant::now();
    let read = dolt
        .fact_projected(&mut tx, &address)
        .await
        .expect("the substrate projects one");
    let one_read = started.elapsed();
    assert_eq!(
        read.as_ref().map(|f| f.content.as_str()),
        Some(format!("write {WRITES}").as_str()),
        "the read took a write that is not the newest",
    );
    assert!(
        one_read < std::time::Duration::from_secs(2),
        "reading one claim written {WRITES} times took {one_read:?}",
    );

    let started = std::time::Instant::now();
    let touched = dolt
        .touched_moments(&mut tx, &key, std::slice::from_ref(&claim.id))
        .await
        .expect("the moments read");
    let touch_read = started.elapsed();
    assert_eq!(
        touched.get(&claim.id).map(ToString::to_string).as_deref(),
        Some("2026-10-07T12:00:00Z"),
        "the moment is not the newest write's",
    );
    assert!(
        touch_read < std::time::Duration::from_secs(2),
        "reading the moment of one claim written {WRITES} times took {touch_read:?}",
    );
    tx.commit().await.expect("the read commits");
}

/// **The collision path, actually watched.** `Draw` and `open_drawing`
/// exist, by their own doc comments, so a test can supply a draw that
/// collides on demand — entropy will not produce a collision on its own.
/// Nothing had ever called either: this is that test.
///
/// A rigged draw hands back an already-taken badge for its first two
/// calls, then a fresh one. The second entity must still land, must wear
/// a badge distinct from the one it collided with, and the draw must
/// have been asked more than once — proving retry happened rather than
/// merely being possible.
#[tokio::test]
async fn a_drawn_badge_that_collides_retries_until_one_is_free() {
    let pool = shared_database("badgecollisionretry")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");

    let first = EntityId::person("person:contract-badge-collision-holder");
    let taken = crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(first.clone(), "First", "contract-fixture"),
    )
    .await
    .expect("the first row is seeded")
    .badge
    .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rigged: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n < 2 {
                taken.clone()
            } else {
                ids::drawing()()
            }
        })
    };

    let colliding_store =
        std::sync::Arc::new(DoltMemory::open_drawing(pool.clone(), rigged).journaled());
    let colliding = crate::testing::legacy::writer_over_store(&pool, colliding_store.clone()).await;
    let second = EntityId::person("person:contract-badge-collision-retried");
    colliding
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");

    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 3,
        "the draw must be asked again after each collision, not just once"
    );

    let mut tx = pool.begin().await.expect("a transaction");
    let known = colliding_store
        .known(&mut tx)
        .await
        .expect("the known rows read");
    tx.commit().await.expect("the read commits");
    let landed = known
        .iter()
        .find(|e| e.id == second)
        .and_then(|e| e.badge.clone())
        .expect("the second entity was badged");
    assert_ne!(
        landed, taken,
        "a collision must never leave two rows wearing the same badge"
    );
}

/// **The other half of the same path: giving up.** A draw that always
/// collides must not hang and must not silently mint a duplicate — it
/// exhausts `ATTEMPTS` and the write comes back an error, the same as
/// `draw_free`'s own doc says `Ok(None)` means.
#[tokio::test]
async fn a_badge_draw_that_never_frees_gives_up_rather_than_duplicating() {
    let pool = shared_database("badgecollisiongiveup")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");

    let first = EntityId::person("person:contract-badge-collision-blocker");
    let taken = crate::testing::legacy::seed_entity_rows(
        &pool,
        NewEntity::new(first.clone(), "First", "contract-fixture"),
    )
    .await
    .expect("the first row is seeded")
    .badge
    .expect("the first entity was badged");

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let never_frees: Draw = {
        let calls = calls.clone();
        let taken = taken.clone();
        std::sync::Arc::new(move || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            taken.clone()
        })
    };

    let stuck = crate::testing::legacy::writer_over_store(
        &pool,
        std::sync::Arc::new(DoltMemory::open_drawing(pool.clone(), never_frees).journaled()),
    )
    .await;
    let second = EntityId::person("person:contract-badge-collision-stuck");
    let result = stuck
        .add_entity(NewEntity::new(second.clone(), "Second", "contract-fixture"))
        .await;
    assert!(
        result.is_err(),
        "a draw that never finds a free badge must fail the write, not hang or duplicate: \
             {result:?}"
    );
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 64,
        "giving up must mean every attempt was spent, not a premature bailout"
    );
}

/// A role's exclusivity against the real store — the same suite the
/// fake answers for, run against a database of its own on the Dolt
/// server this test binary shares.
#[tokio::test]
async fn dolt_satisfies_the_role_claim_contract() {
    let pool = shared_database("roleclaims")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");

    let memory = crate::testing::TestStore::open(&pool).await.into_folded();
    let job = jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::System(
        "jojobot".into(),
    ));
    Box::pin(jojobot_domain::log::claims::job::within(job, async {
        jojobot_domain::memory::testing::contract::run_all_role_claims(&memory).await;
        jojobot_domain::memory::testing::contract::a_renewal_writes_the_lease_to_its_heartbeat_home(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_merge_keeps_the_survivors_renewal_and_drops_the_folded_roles(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::the_heartbeat_home_follows_a_noted_renewal_a_release_and_a_new_claim(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_refused_write_to_the_lease_leaves_the_heartbeat_home_as_it_was(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
        jojobot_domain::memory::testing::contract::a_refused_companion_claim_leaves_the_heartbeat_home_as_it_was(
            &memory,
            &Heartbeats(pool.clone()),
        )
        .await;
    }))
    .await;
}

/// A store and the pool its heartbeat home is read from, for the one contract
/// case that watches the home.
struct Heartbeats(sqlx::MySqlPool);

#[async_trait::async_trait]
impl jojobot_domain::memory::testing::contract::LeaseHeartbeat for Heartbeats {
    async fn heartbeat_of(&self, role: &jojobot_domain::memory::EntityId) -> Option<String> {
        // The home is filed under the role's key, the badge when it wears one.
        let key: Option<String> =
            sqlx::query_scalar("SELECT COALESCE(badge, id) FROM entity WHERE id = ?")
                .bind(role.as_str())
                .fetch_optional(&self.0)
                .await
                .expect("the role is readable");
        sqlx::query_scalar("SELECT moment FROM role_lease_heartbeat WHERE role = ?")
            .bind(key.unwrap_or_else(|| role.to_string()))
            .fetch_optional(&self.0)
            .await
            .expect("the home is readable")
    }
}

/// 🚨 **A value held by a write nobody stamped has no age, and the stores say
/// so the same way.** Writes appended before `field_write.written_at` existed
/// carry NULL there and always will: dating them would claim jojobot learned
/// something at a moment nobody observed. The key arrives without an age while
/// the thing's newest moment is still known from its stamped claim writes, and
/// a later stamped rewrite of the key gives it one.
#[tokio::test]
async fn a_key_held_by_an_unstamped_write_has_no_age() {
    let scratch = Scratch::new("unstamped-key");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("unstamped")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    let subject = EntityId::person("person:milhouse");
    memory
        .add_entity(NewEntity::new(
            subject.clone(),
            "Milhouse",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let write = |value: &str| {
        jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("colour".to_string(), value.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "painted", date(2026, 10, 7))
        })
    };
    memory
        .capture(write("red"))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let stamped = dolt.field_ages(&subject).await.expect("ages read");
    assert!(
        stamped.keys.contains_key("colour"),
        "the positive: a stamped write gives the key an age: {stamped:?}"
    );

    sqlx::query("UPDATE field_write SET written_at = NULL")
        .execute(&pool)
        .await
        .expect("the stamps are taken off");
    let unstamped = dolt.field_ages(&subject).await.expect("ages read");
    assert!(
        !unstamped.keys.contains_key("colour"),
        "a write nobody stamped was given an age: {unstamped:?}"
    );
    assert!(
        unstamped.newest.is_some(),
        "the claim write beside it is still stamped: {unstamped:?}"
    );

    memory
        .capture(write("blue"))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let again = dolt.field_ages(&subject).await.expect("ages read");
    assert!(
        again.keys.contains_key("colour"),
        "a later stamped write gives the key an age again: {again:?}"
    );

    store.stop().await;
}

/// 🚨 **A write with no pointer to a claim write names no writer and no run.**
/// Writes appended before `field_write.fact_write_ordinal` existed carry NULL
/// there and always will. The claim's newest write holds a run, and a read that
/// fell back to it would name a run that did not set the value. The value is
/// unchanged, and the positive beside it: the same write, pointed, names its run.
#[tokio::test]
async fn a_key_write_with_no_pointer_names_no_run() {
    let scratch = Scratch::new("unpointed-key");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("unpointed")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    let subject = EntityId::person("person:milhouse");
    memory
        .add_entity(NewEntity::new(
            subject.clone(),
            "Milhouse",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    memory
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("colour".to_string(), "red".to_string())]
                .into_iter()
                .collect(),
            session: Some("run-alpha".to_string()),
            ..NewFact::about(subject.clone(), "painted", date(2026, 10, 7))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let pointed = dolt.history(&subject, "colour").await.expect("history");
    assert_eq!(
        pointed[0].run.as_deref(),
        Some("run-alpha"),
        "the positive: a pointed write names its run: {pointed:?}"
    );

    sqlx::query("UPDATE field_write SET fact_write_ordinal = NULL")
        .execute(&pool)
        .await
        .expect("the pointers are taken off");
    let unpointed = dolt.history(&subject, "colour").await.expect("history");
    assert_eq!(unpointed[0].value.as_deref(), Some("red"), "{unpointed:?}");
    assert_eq!(unpointed[0].writer, None, "{unpointed:?}");
    assert_eq!(unpointed[0].run, None, "{unpointed:?}");

    store.stop().await;
}

/// 🚨 **A key write is read once, however many runs share the sid it names.** A
/// `sid` is unique only among the runs that are active, so a wrapped run and a
/// later one can hold the same sid, and a read that joined the run's row by sid
/// alone would return the write once for each. The write names its run, the run
/// names its bot, and the positive beside it: the history has the one entry.
#[tokio::test]
async fn a_key_write_is_read_once_when_two_runs_share_a_sid() {
    use jojobot_domain::session::{NewSession, SessionState, Sessions, Sid};
    let scratch = Scratch::new("shared-sid");
    let mut store = Dolt::start(&scratch.0, free_port())
        .await
        .expect("the store comes up");
    let pool = store
        .database("sharedsid")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let dolt = std::sync::Arc::new(DoltMemory::open(pool.clone()).journaled());
    let memory = crate::testing::TestStore::over(&pool, dolt.clone())
        .await
        .into_folded();
    jojobot_domain::memory::kinds::seed(&memory)
        .await
        .expect("the kinds are seeded");

    let bot = EntityId("bot:contract-key-writer".into());
    memory
        .add_entity(NewEntity::new(
            bot.clone(),
            "Key Writer",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    let sessions = crate::dolt::sessions::DoltSessions::open(pool.clone());
    let begin = || NewSession {
        bot: bot.clone(),
        sid: Sid("cnf1".into()),
        focus: "writing keys".into(),
        started_at: jojobot_domain::session::testing::contract::epoch(),
        timezone: None,
        started_on: None,
        id: None,
        key_hash: None,
    };
    sessions.begin(begin()).await.expect("the first run begins");
    sqlx::query("UPDATE session SET state = ? WHERE sid = ?")
        .bind(SessionState::Wrapped.as_token())
        .bind("cnf1")
        .execute(&pool)
        .await
        .expect("the first run ends");
    sessions.begin(begin()).await.expect("a later run begins");
    let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session WHERE sid = ?")
        .bind("cnf1")
        .fetch_one(&pool)
        .await
        .expect("the runs count");
    assert_eq!(held, 2, "two runs hold the one sid");

    let subject = EntityId::person("person:milhouse");
    memory
        .add_entity(NewEntity::new(
            subject.clone(),
            "Milhouse",
            "contract-fixture",
        ))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the guard waves it through");
    memory
        .capture(jojobot_domain::memory::testing::contract::state(NewFact {
            fields: [("colour".to_string(), "red".to_string())]
                .into_iter()
                .collect(),
            session: Some("cnf1".to_string()),
            ..NewFact::about(subject.clone(), "painted", date(2026, 10, 7))
        }))
        .await
        .expect("capture ok")
        .written()
        .expect("the guard waves it through");
    let history = dolt.history(&subject, "colour").await.expect("history");
    assert_eq!(history.len(), 1, "the write comes back once: {history:?}");
    assert_eq!(history[0].run.as_deref(), Some("cnf1"), "{history:?}");
    assert!(
        history[0].writer.is_some(),
        "the run's bot is the writer: {history:?}"
    );

    store.stop().await;
}

/// **Two things merged, and the two shapes the store can hold the merge in.**
/// The merge moves the folded thing's claims onto the survivor today. A merge
/// that leaves them where they were made is the same merge with its rows put
/// back, which is what [`Merged::leave_in_place`] does to the store, with the
/// event untouched. Every read family holds the two shapes to one answer.
struct Merged {
    memory: DoltMemory,
    /// The writer the store is journaled through: an edit is decided over the State
    /// the writer holds, so every write of the fixture runs as its job.
    writer: crate::writer::Writer,
    pool: sqlx::MySqlPool,
    survivor: EntityId,
    folded: EntityId,
    survivor_key: EntityId,
    folded_key: EntityId,
    /// A third thing, and its one claim that points at the folded thing and at
    /// the folded thing's first claim.
    pointing: EntityId,
    pointing_key: EntityId,
    pointing_claim: FactAddress,
    /// For each claim the merge moved: the id it had and the id it was given.
    moved: Vec<(String, String)>,
}

impl Merged {
    /// Make the two things, give each claims, merge them, and keep the keys.
    /// The folded thing's second claim is written twice. **The rows are then
    /// moved as the merge before this one moved them**, so the store is the one a
    /// deployed build filled; [`Merged::before`] and [`Merged::fold`] alone leave
    /// the store as the merge does now.
    async fn make(pool: sqlx::MySqlPool) -> Merged {
        let mut merged = Merged::before(pool).await;
        merged.fold().await;
        merged
    }

    /// Make the two things and give each claims, and keep the keys. Nothing is
    /// merged yet, and `moved` is empty until [`Merged::fold`] lands the merge.
    async fn before(pool: sqlx::MySqlPool) -> Merged {
        crate::testing::TestStore::open(&pool).await;
        let writer = crate::writer::Writer::default();
        let inside = writer.clone();
        writer
            .run(async move { Merged::building(pool, inside).await })
            .await
    }

    async fn building(pool: sqlx::MySqlPool, writer: crate::writer::Writer) -> Merged {
        let memory = DoltMemory::open(pool.clone());
        jojobot_domain::memory::kinds::seed(&memory)
            .await
            .expect("the kinds are seeded");
        let memory = memory.journaled();
        let survivor = EntityId::person("person:homer");
        let folded = EntityId::person("person:apu");
        let pointing = EntityId("bot:moe".into());
        for (handle, name) in [(&survivor, "Homer"), (&folded, "Apu"), (&pointing, "Moe")] {
            let mut entity = NewEntity::new(handle.clone(), name, "fixture");
            if handle == &folded {
                entity.aliases = vec!["Squishee Man".into()];
            }
            memory
                .add_entity(entity)
                .await
                .expect("add_entity ok")
                .written()
                .expect("the guard waves it through");
        }
        // A thing under the folded one, which the merge re-points at the survivor.
        let mut child = NewEntity::new(EntityId("place:leftorium".into()), "Leftorium", "fixture");
        child.parent = Some(folded.clone());
        memory
            .add_entity(child)
            .await
            .expect("add_entity ok")
            .written()
            .expect("the guard waves it through");
        // Fields written in an order that tells a merge that put the folded
        // thing's writes first, or last, from one that places them by the moment
        // each was made: `mood` is written by the survivor, the folded thing and
        // the survivor again; `lunch` by the survivor and then the folded thing.
        let said = |about: &EntityId, what: &str, fields: &[(&str, &str)]| {
            let mut fact = NewFact::about(about.clone(), what, date(2026, 9, 1));
            fact.fields = fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect();
            // A key named `own_...` stays on the record; every other key is set
            // on the thing.
            fact.sets = fact
                .fields
                .keys()
                .filter(|key| !key.starts_with("own_"))
                .cloned()
                .collect();
            fact
        };
        let own = memory
            .capture(said(
                &survivor,
                "keeps bees",
                &[("city", "Springfield"), ("mood", "calm"), ("lunch", "soup")],
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        let mut first_claim = said(
            &folded,
            "runs the store",
            &[
                ("mood", "angry"),
                ("job", "clerk"),
                ("lunch", "salad"),
                ("reports_to", "bot:moe"),
            ],
        );
        // A reference of the claim's own, which moves with the claim.
        first_claim.refs = vec![pointing.clone()];
        let first = memory
            .capture(first_claim)
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        let second = memory
            .capture(said(&folded, "closes at night", &[("own_shift", "night")]))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        memory
            .capture(said(&survivor, "keeps a car", &[("mood", "cheerful")]))
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through");
        memory
            .update_fact(
                &second,
                FactPatch {
                    content: Some("closes at midnight".into()),
                    provenance: Some(Provenance::Inference),
                    // A mark of the claim's own, which moves with the claim.
                    stands_for: Some(vec![own.clone()]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("update_fact ok")
            .written()
            .expect("the guard waves it through");
        // A third thing's claim that points at the folded thing in every way a
        // claim can: an edge, a reference, a field naming it, the claim it was
        // derived from, and a mark naming that claim.
        // Two lists that name both sides of the merge, one under a key nothing
        // declares and one under a declared reference list.
        memory
            .declare_type(
                jojobot_domain::memory::types::DeclaredType::new(
                    "regulars-fixture",
                    vec![jojobot_domain::memory::types::Field::listing(
                        "regulars",
                        jojobot_domain::memory::types::ValueType::Reference,
                    )],
                ),
                None,
            )
            .await
            .expect("the type is declared");
        let mut pointer = said(
            &pointing,
            "knows the grocer",
            &[
                ("friend", "person:apu"),
                ("friends", "person:apu, person:homer"),
                ("regulars", "person:apu, person:homer"),
            ],
        );
        pointer.edge = Some(Edge::new(EdgeShape::Connection, folded.clone()));
        pointer.refs = vec![folded.clone()];
        pointer.derived_from = Some(first.clone());
        let pointing_claim = memory
            .capture(pointer)
            .await
            .expect("capture ok")
            .written()
            .expect("the guard waves it through")
            .address();
        memory
            .update_fact(
                &pointing_claim,
                FactPatch {
                    stands_for: Some(vec![first.clone()]),
                    ..Default::default()
                },
                &EntityId("bot:sigma".into()),
            )
            .await
            .expect("update_fact ok")
            .written()
            .expect("the guard waves it through");
        let mut tx = pool.begin().await.expect("a transaction");
        let (survivor_key, _) = memory
            .resolve(&mut tx, &survivor)
            .await
            .expect("resolve ok")
            .expect("the survivor exists");
        let (folded_key, _) = memory
            .resolve(&mut tx, &folded)
            .await
            .expect("resolve ok")
            .expect("the folded thing exists");
        let (pointing_key, _) = memory
            .resolve(&mut tx, &pointing)
            .await
            .expect("resolve ok")
            .expect("the pointing thing exists");
        tx.commit().await.expect("the read commits");
        Merged {
            memory,
            writer,
            pool,
            survivor,
            folded,
            survivor_key,
            folded_key,
            pointing,
            pointing_key,
            pointing_claim,
            moved: Vec::new(),
        }
    }

    /// An edit of a claim, run as the writer's job: it is decided over the State the
    /// writer holds.
    async fn edit(
        &self,
        address: FactAddress,
        patch: FactPatch,
        caller: EntityId,
    ) -> Result<jojobot_domain::memory::Guarded<Fact>, MemoryError> {
        let memory = self.memory.clone();
        self.writer
            .run(async move { memory.update_fact(&address, patch, &caller).await })
            .await
    }

    /// Fold the one thing into the other, and keep the map the merge event holds.
    async fn fold(&mut self) {
        let (memory, folded, survivor) = (
            self.memory.clone(),
            self.folded.clone(),
            self.survivor.clone(),
        );
        self.moved = self
            .writer
            .run(async move {
                memory
                    .merge(
                        &folded,
                        &survivor,
                        Some("filed twice"),
                        date(2026, 9, 2),
                        // The folded thing has no manager, so only the operator's
                        // assistant may fold in the manager it names.
                        &EntityId(jojobot_domain::memory::ASSISTANT.into()),
                        Some("run-a"),
                    )
                    .await
                    .expect("the fold lands");
                let event = memory
                    .merge_events(Some(&survivor))
                    .await
                    .expect("events read")
                    .pop()
                    .expect("the merge left an event");
                event
                    .claims
                    .iter()
                    .map(|(was, now)| (was.as_str().to_string(), now.as_str().to_string()))
                    .collect()
            })
            .await;
    }
}

/// **What the merge of the code before this one did to the rows**, kept so a case
/// can build a store a deployed build filled. The merge no longer moves a row, so
/// the shape of an older merge is made by applying these moves to the store the
/// merge left.
impl DoltMemory {}

/// Every cell of every row a query returns, as text: a row is compared whole
/// whatever its columns hold.
async fn dump(pool: &sqlx::MySqlPool, sql: &str, binds: &[&str]) -> Vec<Vec<Option<String>>> {
    use sqlx::Row as _;
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for bind in binds {
        query = query.bind(*bind);
    }
    let mut rows: Vec<Vec<Option<String>>> = query
        .fetch_all(pool)
        .await
        .expect("the rows read")
        .iter()
        .map(|row| {
            (0..row.columns().len())
                .map(|at| {
                    row.try_get::<Option<String>, _>(at)
                        .or_else(|_| {
                            row.try_get::<Option<i64>, _>(at)
                                .map(|n| n.map(|n| n.to_string()))
                        })
                        .expect("a cell reads as text or a number")
                })
                .collect()
        })
        .collect();
    rows.sort();
    rows
}

impl Merged {
    /// **The stored rows a merge used to rewrite**: the folded thing's own, the
    /// third thing's claim that points at it in every way a claim can, and the
    /// child that named it as its parent.
    async fn rows_a_merge_used_to_rewrite(&self) -> Vec<(String, Vec<Vec<Option<String>>>)> {
        let folded = self.folded_key.as_str();
        let pointing = self.pointing_key.as_str();
        let mut out = Vec::new();
        for (table, column) in [
            ("fact", "entity"),
            ("fact_write", "entity"),
            ("field_write", "entity"),
            ("field_link", "entity"),
            ("fact_event_metadata", "fact_home"),
            ("fact_event_ref", "fact_home"),
            ("fact_stands_for", "fact_home"),
        ] {
            for (whose, key) in [("folded", folded), ("pointing", pointing)] {
                out.push((
                    format!("{table} of the {whose} thing"),
                    dump(
                        &self.pool,
                        &format!("SELECT * FROM {table} WHERE {column} = ?"),
                        &[key],
                    )
                    .await,
                ));
            }
        }
        out.push((
            "the child".into(),
            dump(
                &self.pool,
                "SELECT id, parent FROM entity WHERE id = ?",
                &["place:leftorium"],
            )
            .await,
        ));
        out
    }
}

/// **A merge writes its event and nothing else of the folded thing's**: the
/// rows that held its claims, their writes, its field writes and links, the
/// pointers other claims hold at it and its child's parent all stay as they were
/// stored, and the survivor still serves every one of them.
#[tokio::test]
async fn a_merge_leaves_the_stored_rows_of_the_folded_thing_as_they_were() {
    let pool = shared_database("merge_leaves_rows")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;

    let before = merged.rows_a_merge_used_to_rewrite().await;
    assert!(
        before.iter().any(|(_, rows)| !rows.is_empty()),
        "the case dumps rows, so an empty comparison cannot pass"
    );
    merged.fold().await;
    let after = merged.rows_a_merge_used_to_rewrite().await;
    for ((table, was), (_, now)) in before.iter().zip(&after) {
        assert_eq!(was, now, "{table} was rewritten by the merge");
    }

    // The positive half: the survivor serves the folded claims under the ids the
    // event gave them, and the merge event reads back with its run.
    let mut tx = pool.begin().await.expect("a transaction");
    let served = merged
        .memory
        .facts_projected(&mut tx, &merged.survivor_key)
        .await
        .expect("the survivor projects");
    tx.commit().await.expect("the read commits");
    assert_eq!(
        served.len(),
        5,
        "the survivor's own, two folded claims and the account: {served:?}"
    );
    for (_, now) in &merged.moved {
        assert!(
            served.iter().any(|fact| fact.id.as_str() == now),
            "{now} is served on the survivor"
        );
    }
    let ids: std::collections::BTreeSet<&str> =
        served.iter().map(|fact| fact.id.as_str()).collect();
    assert_eq!(
        ids.len(),
        served.len(),
        "no two claims are served under one id: {served:?}"
    );
    let event = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")
        .pop()
        .expect("the merge left an event");
    assert_eq!(event.session.as_deref(), Some("run-a"));
}

/// **An edit or a retraction of a merged claim, addressed where the survivor
/// serves it, appends to the claim's own history.** The claim stays stored under
/// the key it was made under, so the write has to land there: filing it under the
/// survivor would start a second claim at one served address and leave the
/// capture out of the history. **Paired**: the claim has two writes after the
/// edit and one claim stands at the address, and a retraction leaves it archived
/// once with nothing active beside it.
#[tokio::test]
async fn an_edit_or_retraction_of_a_merged_claim_appends_to_its_own_history() {
    let pool = shared_database("merge_edit_appends")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    let caller = EntityId("bot:sigma".into());
    let served = |now: &str| FactAddress::new(merged.survivor.clone(), FactId(now.to_string()));
    let at_the_address = |facts: &[Fact], now: &str| {
        facts
            .iter()
            .filter(|fact| fact.id.as_str() == now)
            .cloned()
            .collect::<Vec<_>>()
    };
    let (_, edited_id) = merged.moved[0].clone();
    let (_, retracted_id) = merged.moved[1].clone();

    merged
        .edit(
            served(&edited_id),
            FactPatch {
                content: Some("runs the shop".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            caller.clone(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("the guard waves it through");
    let history = merged
        .memory
        .claim_history(&served(&edited_id))
        .await
        .expect("the history reads");
    assert_eq!(
        history
            .iter()
            .map(|write| write.content.as_str())
            .collect::<Vec<_>>(),
        vec!["runs the store", "runs the shop"],
        "the capture and the edit are one history"
    );
    let listed = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("recall reads");
    assert_eq!(
        at_the_address(&listed, &edited_id).len(),
        1,
        "one claim stands at the edited address: {listed:?}"
    );
    assert_eq!(
        at_the_address(&listed, &edited_id)[0].content,
        "runs the shop"
    );

    {
        let (memory, address, caller) =
            (merged.memory.clone(), served(&retracted_id), caller.clone());
        merged
            .writer
            .run(async move {
                memory
                    .retract(&address, Some("closed"), date(2026, 9, 4), &caller, None)
                    .await
            })
            .await
            .expect("retract ok");
    }
    let listed = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("recall reads");
    let taken_back = at_the_address(&listed, &retracted_id);
    assert_eq!(taken_back.len(), 1, "one claim at the address: {listed:?}");
    assert_eq!(taken_back[0].status, FactStatus::Archived);
}

/// **When two events give one folded claim an address, the survivor serves it at
/// the newest event's, which is where `moved_address` says it went.** A store
/// edited by hand can hold both; the claim-address walk decides which counts, and
/// the read that lists the survivor's claims takes its answer from the same walk.
/// **Paired**: the claim the second event does not touch keeps the id the first
/// event gave it.
#[tokio::test]
async fn two_events_for_one_claim_serve_it_where_the_walk_says_it_went() {
    let pool = shared_database("merge_two_events")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    let (first_was, first_now) = merged.moved[0].clone();
    let (second_was, second_now) = merged.moved[1].clone();

    // A second event for the same folded thing, giving the first claim another id.
    let at = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    for (ordinal, folded_id, survivor_id) in [
        (0_i64, None, None),
        (1, Some(first_was.as_str()), Some("f77")),
    ] {
        sqlx::query(
            "INSERT INTO merge_event
               (merge_no, ordinal, folded, survivor, merged_at, session, folded_id, survivor_id)
             VALUES (?, ?, ?, ?, ?, 'run-b', ?, ?)",
        )
        .bind(first_no + 1)
        .bind(ordinal)
        .bind(merged.folded_key.as_str())
        .bind(merged.survivor_key.as_str())
        .bind(&at)
        .bind(folded_id)
        .bind(survivor_id)
        .execute(&pool)
        .await
        .expect("the second event lands");
    }

    let old = FactAddress::new(merged.folded.clone(), FactId(first_was.clone()));
    let went_to = merged
        .memory
        .moved_address(&old)
        .await
        .expect("reads")
        .expect("the address moved");
    assert_eq!(went_to.local.as_str(), "f77", "the newest event decides");
    let listed = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("recall reads");
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == "f77" && fact.content == "runs the store"),
        "the survivor serves the claim where the walk says it went: {listed:?}"
    );
    assert!(
        listed.iter().all(|fact| fact.id.as_str() != first_now),
        "and not at the id the older event gave it: {listed:?}"
    );
    assert!(
        listed
            .iter()
            .any(|fact| fact.id.as_str() == second_now && fact.content == "closes at midnight"),
        "the claim the second event does not name keeps its id ({second_was}): {listed:?}"
    );
}

/// **The account of stored damage in an answer**, or a failure of the test that says
/// what came back instead. Damage is not an outage: it is its own error, and the
/// outage's error is not it.
fn damage_of<T: std::fmt::Debug>(answer: Result<T, MemoryError>, what_it_is: &str) -> String {
    match answer {
        Err(MemoryError::StoredDamage { what }) => what,
        other => panic!("{what_it_is}, and is answered as stored damage: {other:?}"),
    }
}

/// **Events that lead back to where they began end the walk with an error.** A
/// store edited by hand can hold them; no count of merges is the limit, so only a
/// repeated address stops the walk, and serving a claim at any address on the loop
/// would put it where nobody did. **Paired**: an address the loop does not touch
/// reads as it did.
#[tokio::test]
async fn events_that_lead_back_to_where_they_began_are_an_error_and_not_an_answer() {
    let pool = shared_database("merge_event_loop")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    let (first_was, first_now) = merged.moved[0].clone();
    let (second_was, _) = merged.moved[1].clone();

    // A later event that gives the claim its old address back.
    let at = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    for (ordinal, folded_id, survivor_id) in [
        (0_i64, None, None),
        (1, Some(first_now.as_str()), Some(first_was.as_str())),
    ] {
        sqlx::query(
            "INSERT INTO merge_event
               (merge_no, ordinal, folded, survivor, merged_at, session, folded_id, survivor_id)
             VALUES (?, ?, ?, ?, ?, 'run-b', ?, ?)",
        )
        .bind(first_no + 1)
        .bind(ordinal)
        .bind(merged.survivor_key.as_str())
        .bind(merged.folded_key.as_str())
        .bind(&at)
        .bind(folded_id)
        .bind(survivor_id)
        .execute(&pool)
        .await
        .expect("the loop's event lands");
    }

    let old = FactAddress::new(merged.folded.clone(), FactId(first_was.clone()));
    let looped = merged.memory.moved_address(&old).await;
    let what = damage_of(looped, "a loop is damage");
    // **The things in the loop are named by their handles**, and the keys the
    // store files them under are told to nobody.
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
    assert!(
        !what.contains(merged.folded_key.as_str()) && !what.contains(merged.survivor_key.as_str()),
        "a key the store files them under reached the answer: {what}"
    );
    let untouched = FactAddress::new(merged.folded.clone(), FactId(second_was.clone()));
    assert!(
        merged.memory.moved_address(&untouched).await.is_ok(),
        "an address the loop does not touch still reads"
    );
}

/// **A pointer to a thing whose merges lead back to where they began is an
/// error.** The events name only the two things, so no claim address is on the
/// loop and the claim walks have nothing to say; the walk of a pointer to its
/// survivor meets the loop alone. **Paired**: the same read answers before the
/// loop is there.
#[tokio::test]
async fn a_pointer_into_a_loop_of_merged_things_is_an_error_and_not_an_answer() {
    let pool = shared_database("merge_pointer_loop")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    assert!(
        merged.memory.recall(&merged.pointing).await.is_ok(),
        "the read answers while the merges end"
    );

    let at = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    sqlx::query(
        "INSERT INTO merge_event (merge_no, ordinal, folded, survivor, merged_at, session)
         VALUES (?, 0, ?, ?, ?, 'run-b')",
    )
    .bind(first_no + 1)
    .bind(merged.survivor_key.as_str())
    .bind(merged.folded_key.as_str())
    .bind(&at)
    .execute(&pool)
    .await
    .expect("the loop's event lands");

    let pointing = merged.memory.recall(&merged.pointing).await;
    let what = damage_of(pointing, "a pointer into a loop is damage");
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

/// **Names an older merge moved onto the survivor read cleanly and are not named
/// twice.** The build before this one wrote the folded thing's display name and
/// aliases into the survivor's alias rows and deleted the folded thing's. No row
/// is rewritten to read such a store: the moved names are the survivor's aliases
/// as stored, and the survivor's folded names add only what no alias already
/// holds. **Paired** with a merge made now, which moves nothing and names the
/// folded thing's names apart.
#[tokio::test]
async fn names_an_older_merge_moved_read_cleanly_and_are_not_named_twice() {
    let pool = shared_database("merge_older_names")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;

    let listed = |memory: &DoltMemory, id: &EntityId| {
        let id = id.clone();
        let memory = memory.clone();
        async move {
            memory
                .list_entities(None)
                .await
                .expect("the roster reads")
                .into_iter()
                .find(|entity| entity.id == id)
                .expect("the thing is listed")
        }
    };
    let now = listed(&merged.memory, &merged.survivor).await;
    assert!(
        now.aliases.is_empty(),
        "a merge made now moves nothing: {now:?}"
    );
    assert_eq!(
        now.folded_names,
        ["Apu", "Squishee Man"],
        "and names the folded thing's names apart: {now:?}"
    );

    // The store the older build filled: the names are the survivor's own rows.
    for (ordinal, alias) in [(1_i64, "Apu"), (2, "Squishee Man")] {
        sqlx::query("INSERT INTO entity_alias (entity, ordinal, alias) VALUES (?, ?, ?)")
            .bind(merged.survivor_key.as_str())
            .bind(ordinal)
            .bind(alias)
            .execute(&pool)
            .await
            .expect("the older merge's alias row lands");
    }
    sqlx::query("DELETE FROM entity_alias WHERE entity = ?")
        .bind(merged.folded_key.as_str())
        .execute(&pool)
        .await
        .expect("the older merge cleared the folded thing's aliases");

    let older = listed(&merged.memory, &merged.survivor).await;
    assert_eq!(
        older.aliases,
        ["Apu", "Squishee Man"],
        "the moved names are the survivor's aliases as stored: {older:?}"
    );
    assert!(
        older.folded_names.is_empty(),
        "and are not named a second time: {older:?}"
    );
}

/// **Two things folded into each other hold nothing, and the read says why.** A
/// key that was folded away holds nothing of its own, and a pair folded into each
/// other have no survivor to hold it. The read that met the pair answered with no
/// claims, which says the thing has none. It answers stored damage, naming both.
/// **Paired**: the survivor held its claims before the loop.
#[tokio::test]
async fn things_folded_into_each_other_are_damage_and_not_an_empty_thing() {
    let pool = shared_database("merge_pair_loop")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    let held = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    let at = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    sqlx::query(
        "INSERT INTO merge_event (merge_no, ordinal, folded, survivor, merged_at, session)
         VALUES (?, 0, ?, ?, ?, 'run-b')",
    )
    .bind(first_no + 1)
    .bind(merged.survivor_key.as_str())
    .bind(merged.folded_key.as_str())
    .bind(&at)
    .execute(&pool)
    .await
    .expect("the loop's event lands");

    let what = damage_of(
        merged.memory.recall(&merged.survivor).await,
        "a pair folded into each other is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.survivor.as_str()),
        "the loop names its things: {what}"
    );
}

/// **A loop among the things folded into a survivor is damage, though the
/// survivor is in none of it.** One thing folded into the survivor, a second
/// folded into the first, and the first folded into the second: the survivor
/// still stands, and the things beneath it have no end. The read of the
/// survivor names the two, and not the survivor. **Paired**: the survivor held
/// its claims before the loop.
#[tokio::test]
async fn a_loop_beneath_a_survivor_is_damage_naming_the_things_in_it() {
    let pool = shared_database("merge_beneath_loop")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;
    let held = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("the survivor reads while the merges end");
    assert!(!held.is_empty(), "the survivor holds its claims");

    let at = merged
        .memory
        .merge_events(Some(&merged.survivor))
        .await
        .expect("events read")[0]
        .merged_at
        .to_string();
    let first_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");
    // The third thing is folded into the folded one, and the folded one into the
    // third: the two lead to each other, below the survivor.
    for (offset, (folded, survivor)) in [
        (&merged.pointing_key, &merged.folded_key),
        (&merged.folded_key, &merged.pointing_key),
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO merge_event (merge_no, ordinal, folded, survivor, merged_at, session)
             VALUES (?, 0, ?, ?, ?, 'run-b')",
        )
        .bind(first_no + 1 + offset as i64)
        .bind(folded.as_str())
        .bind(survivor.as_str())
        .bind(&at)
        .execute(&pool)
        .await
        .expect("the loop's event lands");
    }

    let what = damage_of(
        merged.memory.recall(&merged.survivor).await,
        "a loop beneath a survivor is damage",
    );
    assert!(
        what.contains(merged.folded.as_str()) && what.contains(merged.pointing.as_str()),
        "the loop names the things in it: {what}"
    );
    assert!(
        !what.contains(merged.survivor.as_str()),
        "and not the survivor, which is in none of it: {what}"
    );
}

/// **A claim stored under the folded thing that no merge event lists is named,
/// not dropped.** The survivor serves every claim the event maps, names the one
/// it cannot serve as left out with the reason and the address that reads it,
/// and the address reads it. **Paired**: the mapped claims are all still served,
/// and a thing nobody merged into names nothing.
#[tokio::test]
async fn a_claim_under_the_folded_thing_that_no_event_lists_is_named_and_readable() {
    let pool = shared_database("merge_unmapped")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let mut merged = Merged::before(pool.clone()).await;
    merged.fold().await;

    // A claim that landed under the folded key after the merge: the event holds
    // no id for it.
    for statement in [
        "INSERT INTO fact (entity, id, content, provenance, status, recorded_at)
         VALUES (?, 'f9', 'a stray claim', 'inference', 'active', '2026-09-03')",
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, provenance, status, recorded_at)
         VALUES (?, 'f9', 1, 'a stray claim', 'inference', 'active', '2026-09-03')",
    ] {
        sqlx::query(statement)
            .bind(merged.folded_key.as_str())
            .execute(&pool)
            .await
            .expect("the stray claim lands");
    }
    let merge_no: i64 = sqlx::query_scalar("SELECT merge_no FROM merge_event WHERE ordinal = 0")
        .fetch_one(&pool)
        .await
        .expect("the event is there");

    let doc = merged
        .memory
        .scan_entity(&merged.survivor)
        .await
        .expect("the scan reads")
        .expect("the survivor is there");
    let address = FactAddress::new(merged.folded.clone(), FactId("f9".into()));
    assert_eq!(
        doc.unmapped,
        vec![jojobot_domain::memory::unmapped::UnmappedClaim {
            address: address.clone(),
            merge_no: merge_no as u64,
        }],
        "the claim is named"
    );
    assert_eq!(
        doc.unmapped[0].reason(),
        format!("unmapped by merge event {merge_no}")
    );
    // The positive half: everything the event maps is still served, and the
    // stray claim is not served under any id.
    assert_eq!(doc.facts.len(), 5, "{:?}", doc.facts);
    assert!(
        doc.facts.iter().all(|fact| fact.content != "a stray claim"),
        "the stray claim is left out of the survivor's claims"
    );
    // The address named reads the claim.
    let history = merged
        .memory
        .claim_history(&address)
        .await
        .expect("the address reads");
    assert_eq!(history.len(), 1, "{history:?}");
    // **The folded key lists no claim of its own, and the survivor serves
    // the mapped ones**, the same contract the fake is held to.
    let mapped = merged
        .memory
        .recall(&merged.survivor)
        .await
        .expect("recall reads")
        .into_iter()
        .find(|fact| fact.content != "a stray claim")
        .expect("the survivor serves a claim the event maps")
        .content;
    jojobot_domain::memory::testing::contract::a_claim_under_a_folded_key_that_no_event_lists_is_served_to_nobody(
        &merged.memory,
        &merged.survivor,
        &merged.folded,
        "a stray claim",
        &mapped,
    )
    .await;
    // A thing nobody merged into names nothing.
    let other = merged
        .memory
        .scan_entity(&merged.pointing)
        .await
        .expect("the scan reads")
        .expect("the thing is there");
    assert!(other.unmapped.is_empty(), "{:?}", other.unmapped);
}

/// What one write of a claim kept: its references and its mark, as handles.
type KeptMarks = (Option<Vec<String>>, Option<Vec<String>>);

/// The refs and the mark of every write of a claim, as the claim's history
/// serves them: one entry per write.
fn kept_marks_of(writes: &[ClaimWrite]) -> Vec<KeptMarks> {
    writes
        .iter()
        .map(|write| {
            (
                write
                    .refs
                    .as_ref()
                    .map(|refs| refs.iter().map(|r| r.as_str().to_string()).collect()),
                write.stands_for.as_ref().map(|marked| {
                    marked
                        .iter()
                        .map(|a| format!("{}#{}", a.home.as_str(), a.local.as_str()))
                        .collect()
                }),
            )
        })
        .collect()
}

/// **The history follows a second merge too**: the survivor is folded into a
/// third thing, and the claim's history names that thing and the id its first
/// claim has there.
#[tokio::test]
async fn a_claims_history_serves_its_kept_marks_through_a_chain_of_merges() {
    let pool = shared_database("merged_kept_marks_chain")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let merged = Merged::make(pool.clone()).await;
    let lisa = EntityId::person("person:lisa");
    {
        let (memory, survivor, lisa) =
            (merged.memory.clone(), merged.survivor.clone(), lisa.clone());
        merged
            .writer
            .run(async move {
                memory
                    .add_entity(NewEntity::new(lisa.clone(), "Lisa", "fixture"))
                    .await
                    .expect("add_entity ok")
                    .written()
                    .expect("the guard waves it through");
                memory
                    .merge(
                        &survivor,
                        &lisa,
                        Some("filed twice again"),
                        date(2026, 9, 3),
                        &EntityId("bot:assistant".into()),
                        Some("run-b"),
                    )
                    .await
                    .expect("the second fold lands");
            })
            .await;
    }

    let history = kept_marks_of(
        &merged
            .memory
            .claim_history(&merged.pointing_claim)
            .await
            .expect("the history reads"),
    );
    assert_eq!(
        history,
        vec![
            (Some(vec!["person:lisa".to_string()]), Some(Vec::new())),
            (
                Some(vec!["person:lisa".to_string()]),
                Some(vec!["person:lisa#f3".to_string()])
            ),
        ]
    );
}

/// **A thought dropped by a capture is archived by the session that captured**,
/// on the real store.
#[tokio::test]
async fn a_dropped_thought_is_archived_by_the_capturing_session_in_the_real_store() {
    let pool = shared_database("drop_session")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    jojobot_domain::memory::testing::contract::a_dropped_thought_is_archived_by_the_session_that_captured(&memory)
        .await;
}

/// **A foreign thought keeps its author through a chain of merges**, on the
/// real store: the claim sits under the key it was made under while it is served
/// under another, and the survivor's cap is judged against who wrote it.
#[tokio::test]
async fn a_nested_merge_keeps_a_foreign_thoughts_author_in_the_real_store() {
    let pool = shared_database("nested_merge_author")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    jojobot_domain::memory::testing::contract::a_nested_merge_keeps_a_foreign_thoughts_author_when_the_cap_is_judged(
        &memory,
    )
    .await;
}

/// **A bot folded into another reads as the survivor in a claim's history**,
/// on the real store: the write holds the folded bot's id, and the reader
/// follows the fold to the survivor.
#[tokio::test]
async fn a_bot_folded_into_another_reads_as_the_survivor_in_the_real_stores_history() {
    let pool = shared_database("folded_writer")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    jojobot_domain::memory::testing::contract::a_bot_folded_into_another_reads_as_the_survivor_in_a_claims_history(
        &memory,
    )
    .await;
}

/// **A record filed by a bot that was folded into another makes the survivor a
/// writer of the thread**, on the real store.
#[tokio::test]
async fn a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer_in_the_real_store() {
    let pool = shared_database("folded_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    jojobot_domain::memory::testing::contract::a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer(
        &memory,
    )
    .await;
}

/// **A record that sets a bot request's key makes its filer a writer of the
/// thread**, on the real store: the writes it reads to tell a ceiling's setting
/// from a fill leave the request keys out.
#[tokio::test]
async fn a_record_setting_a_request_key_makes_its_filer_a_writer_in_the_real_store() {
    let pool = shared_database("request_key_filler")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let memory = crate::testing::TestStore::open(&pool).await.into_folded();

    jojobot_domain::memory::testing::contract::a_record_setting_a_request_key_makes_its_filer_a_writer_of_the_thread(
        &memory,
    )
    .await;
}
