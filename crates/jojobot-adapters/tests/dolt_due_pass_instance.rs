//! A blank setting clears its held key without erasing an unrelated setting.

use jiff::civil::date;
use jojobot_adapters::testing::{TestStore, shared_database};
use jojobot_domain::memory::{EntityId, NewEntity};
use jojobot_domain::testing::*;

/// The stored fold removes a blank source; the due arithmetic belongs to MCP.
#[tokio::test]
async fn a_blank_due_source_is_absent_from_the_stored_fold() {
    let pool = shared_database("memory")
        .await
        .expect("a database of its own");
    let memory_store = TestStore::open(&pool).await;
    let work = EntityId("work:contract-stored-target".into());
    memory_store
        .writes
        .add_entity(NewEntity::new(
            work.clone(),
            "Contract Stored Target",
            "fixture",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    memory_store
        .writes
        .capture(
            build_new_fact(work.clone(), "a decision has a day", date(2026, 8, 1))
                .with_fields(
                    [
                        ("decide_by".into(), "2026-09-01".into()),
                        ("note".into(), "retained".into()),
                    ]
                    .into(),
                )
                .with_sets(["decide_by".into(), "note".into()].into()),
        )
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    assert_eq!(
        memory_store.reads.fields(&work).expect("fields read")["decide_by"],
        "2026-09-01"
    );
    memory_store
        .writes
        .capture(
            build_new_fact(work.clone(), "the decision has no day", date(2026, 8, 2))
                .with_fields([("decide_by".into(), String::new())].into())
                .with_sets(["decide_by".into()].into()),
        )
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let held = memory_store.reads.fields(&work).expect("fields read");
    assert!(!held.contains_key("decide_by"), "{held:?}");
    assert!(!held.contains_key("due_on"), "{held:?}");
    assert_eq!(held["note"], "retained");
}
