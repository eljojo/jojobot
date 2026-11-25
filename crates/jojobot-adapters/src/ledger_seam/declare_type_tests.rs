//! **`declare_type` through `Writes` over the seam's port.** A declaration is decided over
//! the claims State and committed as one append: the event that declares it, with the id of
//! the call spent in the batch. No store stands behind the handle.

use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::types::{DeclaredType, Field, Origin, ValueType};
use jojobot_domain::memory::{EntityId, MemoryError, NewEntity, NewFact};
use jojobot_domain::request;

use super::logstore_tests::{a_call, landed_under_alpha, reads_of, writes_with_a_bot_and_homer};

fn card(name: &str, origin: Origin, key: &str) -> DeclaredType {
    DeclaredType {
        name: name.into(),
        fields: vec![Field::new(key, ValueType::Number)],
        origin,
        must: None,
    }
}

async fn batches(log: &InMemoryLog) -> usize {
    log.read_from(Position(0), 100)
        .await
        .expect("the log reads")
        .len()
}

/// **A declaration lands as one append and reads back; the same declaration again appends
/// nothing.**
#[tokio::test]
async fn a_declaration_lands_as_one_append_and_a_repeat_appends_nothing() {
    let (writes, seam, log, _) = writes_with_a_bot_and_homer().await;
    let reads = reads_of(&seam);
    let before = batches(&log).await;

    let declared = writes
        .declare_type(card("tally", Origin::Declared, "tusks"), None)
        .await
        .expect("the declaration commits");

    assert_eq!(declared.name, "tally");
    assert_eq!(batches(&log).await, before + 1, "one append");
    let held = reads.declared_types().await.expect("the State reads");
    assert!(held.iter().any(|held| held.name == "tally"), "{held:?}");

    writes
        .declare_type(card("tally", Origin::Declared, "tusks"), None)
        .await
        .expect("the repeat answers");
    assert_eq!(
        batches(&log).await,
        before + 1,
        "the same declaration appends nothing"
    );
}

/// **A caller's declaration over a shipped one is refused and appends nothing.**
#[tokio::test]
async fn a_callers_declaration_over_a_shipped_one_is_refused() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    writes
        .declare_type(card("tally", Origin::Shipped, "tusks"), None)
        .await
        .expect("the shipped declaration commits");
    let before = batches(&log).await;

    let refused = writes
        .declare_type(card("tally", Origin::Declared, "tusks"), None)
        .await;

    assert!(
        matches!(refused, Err(MemoryError::ShippedType { .. })),
        "{refused:?}"
    );
    assert_eq!(batches(&log).await, before);
}

/// **A shipped declaration over a caller's takes the name, and the State remembers what the
/// caller's held.**
#[tokio::test]
async fn a_shipped_declaration_over_a_callers_displaces_it() {
    let (writes, seam, _log, _) = writes_with_a_bot_and_homer().await;
    let reads = reads_of(&seam);
    writes
        .declare_type(card("tally", Origin::Declared, "tusks"), None)
        .await
        .expect("the caller's declaration commits");

    writes
        .declare_type(card("tally", Origin::Shipped, "horns"), None)
        .await
        .expect("the shipped declaration takes the name");

    let displaced = reads
        .displaced_type("tally")
        .await
        .expect("the State reads")
        .expect("the caller's declaration is remembered");
    assert_eq!(displaced.fields[0].key, "tusks");
    // And a caller's declaration over it is now refused, with what was displaced.
    let refused = writes
        .declare_type(card("tally", Origin::Declared, "tusks"), None)
        .await;
    assert!(
        matches!(
            refused,
            Err(MemoryError::ShippedType {
                displaced: Some(_),
                ..
            })
        ),
        "{refused:?}"
    );
}

/// **A declaration that is no type is refused and appends nothing.**
#[tokio::test]
async fn an_invalid_declaration_is_refused() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    let before = batches(&log).await;

    let refused = writes
        .declare_type(card("", Origin::Declared, "tusks"), None)
        .await;

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(batches(&log).await, before);
}

/// **A declaration that carries an id spends it in its batch**, answered with the name.
#[tokio::test]
async fn a_declaration_spends_the_id_of_its_call() {
    let (writes, seam, _log, _) = writes_with_a_bot_and_homer().await;
    let scope = a_call("alpha");

    request::within(
        scope.clone(),
        request::armed(async {
            writes
                .declare_type(card("tally", Origin::Declared, "tusks"), None)
                .await
        }),
    )
    .await
    .expect("the declaration commits");

    assert!(scope.was_spent(), "the call's id is spent");
    let landed = landed_under_alpha(&seam).expect("the ledger holds the id");
    assert!(landed.contains("tally"), "{landed}");
}

/// A claim that sets `key` to `value` on `about`, as a write of the key.
fn writing(about: &EntityId, key: &str, value: &str) -> NewFact {
    let mut fact = NewFact::about(about.clone(), "a number", jiff::civil::date(2026, 11, 1));
    fact.fields.insert(key.into(), value.into());
    fact.sets.insert(key.into());
    fact
}

/// **A declaration that would change a number a member of a numbered collection holds is
/// refused.** A collection numbers its members by a key; a member written twice under the key
/// holds the newest write, and declaring the key a counter would make it the sum, so its
/// number would move without a write to it.
#[tokio::test]
async fn a_declaration_that_moves_a_members_number_is_refused() {
    let (writes, _seam, log, _) = writes_with_a_bot_and_homer().await;
    let collection = EntityId("topic:alpha".into());
    let member = EntityId("topic:beta".into());
    writes
        .add_entity(NewEntity::new(collection.clone(), "Alpha", "fixture"))
        .await
        .expect("the collection commits");
    writes
        .add_entity(NewEntity {
            parent: Some(collection.clone()),
            ..NewEntity::new(member.clone(), "Beta", "fixture")
        })
        .await
        .expect("the member commits");
    writes
        .capture(writing(&collection, "numbers_by", "number"))
        .await
        .expect("the collection is numbered");
    for _ in 0..2 {
        writes
            .capture(writing(&member, "number", "1"))
            .await
            .expect("the member is written");
    }
    let mut counter = Field::new("number", ValueType::Number);
    counter.folds = jojobot_domain::memory::types::Fold::Sum;
    let counting = DeclaredType {
        name: "topic".into(),
        fields: vec![counter],
        origin: Origin::Declared,
        must: None,
    };
    let before = batches(&log).await;

    let refused = writes.declare_type(counting, None).await;

    assert!(
        refused.is_err(),
        "the member's number would move: {refused:?}"
    );
    assert_eq!(batches(&log).await, before, "a refusal appends nothing");
}
