//! **A plan the merge cannot apply is an error and not a skipped step**: a section
//! or a tick the plan places that the duplicate does not hold stops the merge, so
//! the transaction is dropped and the document or list is not left half placed.

use super::*;
use jojobot_domain::log::ObjectId;
use jojobot_domain::log::claims::MergePlan;
use jojobot_domain::memory::document::Relocated;
use jojobot_domain::memory::entries::TickMoved;
use jojobot_domain::memory::{FactId, MemoryError};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_whose_plan_places_what_the_duplicate_does_not_hold_is_refused() {
    let pool = shared_database("merge_plan_unheld")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    for handle in ["document:alpha", "document:beta", "list:alpha", "list:beta"] {
        crate::testing::legacy::seed_entity_rows(
            &pool,
            NewEntity::new(EntityId(handle.into()), "Fixture", "fixture"),
        )
        .await
        .expect("legacy entity rows");
    }
    let memory = DoltMemory::open(pool.clone());
    let plan = |placed: Vec<Relocated>, ticks: Vec<TickMoved>| MergePlan {
        folded: ObjectId("folded".into()),
        survivor: ObjectId("survivor".into()),
        moves: Vec::new(),
        account: FactId("f1".into()),
        records: Vec::new(),
        writes: Vec::new(),
        placed,
        ticks,
    };
    let section = Relocated {
        fact: FactId("f9".into()),
        order: "5".into(),
        continues: None,
    };
    let tick = TickMoved {
        fact: FactId("f9".into()),
        entry: "f1".into(),
    };
    let handle = |h: &str| EntityId(h.into());
    for (what, folded, survivor, plan) in [
        (
            "a section",
            handle("document:alpha"),
            handle("document:beta"),
            plan(vec![section], Vec::new()),
        ),
        (
            "a tick",
            handle("list:alpha"),
            handle("list:beta"),
            plan(Vec::new(), vec![tick]),
        ),
    ] {
        let mut tx = pool.begin().await.expect("a transaction");
        let refused = memory
            .merge_in(
                &mut tx,
                &folded,
                &survivor,
                None,
                date(2026, 10, 4),
                &folded,
                None,
                Some(&plan),
            )
            .await;
        assert!(
            matches!(&refused, Err(MemoryError::InvalidFact(_))),
            "{what}: {refused:?}"
        );
    }
}
