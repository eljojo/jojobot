//! **What a store journaled in Dolt keeps of a key's writes.** Every write of a
//! key stays readable in order, an edit is a write on the record it edited, a
//! clear is a write that takes the key off, and a key declared a counter folds
//! to the total of its writes.
//!
//! **What these cases read is the claims State, not Dolt rows.** `TestStore::port`
//! is the memory port over the writes and reads of the served stack: history,
//! fields and declared types answer from the State, and Dolt holds the log
//! beneath it. So the cases run the retired contract over a Dolt-journaled log.
//! That is stronger than the in-memory log world, and it is not a read of the
//! store's own rows. The deciders below hold the fold and the trail on the pure
//! State; these hold that the same answers come back after a write has gone
//! through the Dolt-journaled log.

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{TestStore, shared_database};
use jojobot_domain::memory::testing::contract::{state, state_patch};
use jojobot_domain::memory::types::{DeclaredType, Field, Fold, ValueType};
use jojobot_domain::memory::{EntityId, FactStatus, NewEntity};
use jojobot_domain::testing::*;

async fn store() -> jojobot_domain::memory::testing::LogMemory {
    let pool = shared_database("memory")
        .await
        .expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    TestStore::open(&pool).await.port()
}

async fn thing(store: &jojobot_domain::memory::testing::LogMemory, handle: &str) -> EntityId {
    let id = EntityId(handle.into());
    store
        .add_entity(NewEntity::new(id.clone(), handle, "fixture"))
        .await
        .expect("add_entity succeeds")
        .written()
        .expect("nothing blocks the fixture");
    id
}

fn values(history: &[jojobot_domain::memory::FieldWrite]) -> Vec<Option<&str>> {
    history.iter().map(|w| w.value.as_deref()).collect()
}

/// A declared counter reads back as its fold, folds to the total of three
/// writes, and keeps all three; a key nobody declared takes its newest write.
#[tokio::test]
async fn dolt_folds_a_declared_counter_and_keeps_each_write() {
    let store = store().await;
    let subject = thing(&store, "person:contract-totalled").await;
    store
        .declare_type(
            DeclaredType::new(
                "contract-snacking",
                vec![
                    Field::summing("donuts").needed(),
                    Field::required("mood", ValueType::Text),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type succeeds");
    assert_eq!(
        store
            .declared_types()
            .iter()
            .find(|t| t.name == "contract-snacking")
            .and_then(|t| t.field("donuts"))
            .map(|f| f.folds),
        Some(Fold::Sum),
        "the fold survives the store"
    );

    for (nth, mood) in [(1, "hopeful"), (2, "content"), (3, "queasy")] {
        store
            .capture(state(
                build_new_fact(
                    subject.clone(),
                    format!("a donut, number {nth}"),
                    date(2026, 7, 1),
                )
                .with_fields(
                    [
                        ("donuts".to_string(), "1".to_string()),
                        ("mood".to_string(), mood.to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
            ))
            .await
            .expect("capture succeeds")
            .written()
            .expect("nothing blocks it");
    }

    let held = store.fields(&subject).await.expect("the fields read");
    assert_eq!(
        held.get("donuts").map(String::as_str),
        Some("3"),
        "{held:?}"
    );
    assert_eq!(
        held.get("mood").map(String::as_str),
        Some("queasy"),
        "{held:?}"
    );
    let history = store
        .history(&subject, "donuts")
        .await
        .expect("history reads");
    assert_eq!(
        values(&history),
        vec![Some("1"), Some("1"), Some("1")],
        "the projection adds them up and the store keeps each one"
    );
}

/// A hundred writes of one key read back as one value and a hundred writes,
/// oldest first, each on a record of its own and Active.
#[tokio::test]
async fn dolt_keeps_every_one_of_a_hundred_writes_of_a_key() {
    let store = store().await;
    let subject = thing(&store, "person:contract-counted").await;
    let written = 100;
    for nth in 1..=written {
        store
            .capture(state(
                build_new_fact(
                    subject.clone(),
                    format!("ate one, number {nth}"),
                    date(2026, 7, 1),
                )
                .with_fields(
                    [("donuts_eaten".to_string(), nth.to_string())]
                        .into_iter()
                        .collect(),
                ),
            ))
            .await
            .expect("capture succeeds")
            .written()
            .expect("nothing blocks it");
    }
    let held = store.fields(&subject).await.expect("the fields read");
    assert_eq!(
        held.get("donuts_eaten").map(String::as_str),
        Some("100"),
        "the ordinary read is the newest write"
    );
    let history = store
        .history(&subject, "donuts_eaten")
        .await
        .expect("history reads");
    assert_eq!(
        history.len(),
        written,
        "the count of the writes is the answer"
    );
    assert_eq!(history.first().map(|w| w.value.as_deref()), Some(Some("1")));
    assert_eq!(
        history.last().map(|w| w.value.as_deref()),
        Some(Some("100"))
    );
    assert!(
        history
            .iter()
            .all(|w| w.recorded_at == date(2026, 7, 1) && w.status == FactStatus::Active),
        "each write says when it happened and that its record stands"
    );
    let records: std::collections::BTreeSet<String> =
        history.iter().map(|w| w.fact.to_string()).collect();
    assert_eq!(
        records.len(),
        written,
        "each sitting is a record of its own"
    );
}

/// An edit is a write on the record it edited: both values are in the history,
/// oldest first, on one address.
#[tokio::test]
async fn dolt_keeps_the_value_an_edit_replaced() {
    let store = store().await;
    let subject = thing(&store, "person:contract-appended").await;
    let captured = store
        .capture(state(
            build_new_fact(subject.clone(), "the annual service", date(2026, 4, 18)).with_fields(
                [("cost".to_string(), "40".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("capture succeeds")
        .written()
        .expect("nothing blocks it");
    store
        .update_fact(
            &captured.address(),
            state_patch(
                build_fact_patch().with_fields(
                    [("cost".to_string(), "45".to_string())]
                        .into_iter()
                        .collect(),
                ),
            ),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("update_fact succeeds")
        .written()
        .expect("nothing blocks the edit");

    let seen = store
        .recall(&subject)
        .await
        .expect("recall reads")
        .into_iter()
        .find(|f| f.id == captured.id)
        .expect("recall returns the edited fact");
    assert_eq!(
        seen.fields.get("cost").map(String::as_str),
        Some("45"),
        "the record reads back edited"
    );
    let history = store
        .history(&subject, "cost")
        .await
        .expect("history reads");
    assert_eq!(
        values(&history),
        vec![Some("40"), Some("45")],
        "{history:?}"
    );
    assert!(
        history.iter().all(|w| w.fact == captured.address()),
        "an edit is a write on the record it edited"
    );
}

/// A clear is a write: the key leaves the record and the history keeps the
/// write that set it, then the write that took it off.
#[tokio::test]
async fn dolt_keeps_the_writes_a_clear_left_behind() {
    let store = store().await;
    let subject = thing(&store, "person:contract-cleared").await;
    let captured = store
        .capture(state(
            build_new_fact(subject.clone(), "the annual service", date(2026, 4, 18)).with_fields(
                [("done_on".to_string(), "2026-04-18".to_string())]
                    .into_iter()
                    .collect(),
            ),
        ))
        .await
        .expect("capture succeeds")
        .written()
        .expect("nothing blocks it");
    store
        .update_fact(
            &captured.address(),
            build_fact_patch().with_clear_fields(vec!["done_on".to_string()]),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("update_fact succeeds")
        .written()
        .expect("nothing blocks the clear");
    let seen = store
        .recall(&subject)
        .await
        .expect("recall reads")
        .into_iter()
        .find(|f| f.id == captured.id)
        .expect("recall returns the cleared fact");
    assert!(
        !seen.fields.contains_key("done_on"),
        "the cleared key is not current truth any more: {seen:?}"
    );
    let history = store
        .history(&subject, "done_on")
        .await
        .expect("history reads");
    assert_eq!(
        values(&history),
        vec![Some("2026-04-18"), None],
        "the write that set it and the write that took it off, in order"
    );
}
