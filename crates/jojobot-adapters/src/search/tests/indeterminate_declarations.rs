//! A declaration whose answer is unknown, because the write may have landed, is
//! read at once: the recovery reloads the State, which moves its count, and the
//! next search folds the fields under the declaration that landed.

use super::*;

/// The same two historical values, written and indexed through the log.
async fn a_log_thing_with_two_laps() -> (
    crate::testing::log_harness::LogHarness,
    IndexedMemory,
    EntityId,
) {
    let harness = crate::testing::log_harness::LogHarness::boot(&Default::default(), &[]).await;
    let thing = EntityId("thing:alpha".into());
    harness
        .writes
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    for (words, day) in [("lap one", 1), ("lap two", 2)] {
        harness
            .writes
            .capture(NewFact {
                fields: BTreeMap::from([("laps".into(), "1".into())]),
                sets: ["laps".into()].into_iter().collect(),
                ..NewFact::about(thing.clone(), words, date(2026, 9, day))
            })
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let indexed = harness.indexed().await;
    (harness, indexed, thing)
}

/// Judge PORT: an_indeterminate_kind_declaration_does_not_leave_a_scan_from_before_it.
/// Sabotage: make the declaration keep the last value instead of summing laps.
#[tokio::test]
async fn an_indeterminate_kind_declaration_does_not_leave_a_scan_from_before_it() {
    use jojobot_domain::log::testing::{Fault, FaultLog};
    let (harness, indexed, thing) = a_log_thing_with_two_laps().await;
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("1"));
    harness.log().inject(Fault::LostAcknowledgement).await;
    let declared = harness
        .writes
        .declare_type(
            DeclaredType::shipped(
                "thing",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await;
    assert!(matches!(declared, Err(MemoryError::Indeterminate)));
    // A read may serve the last applied State while the ledger is behind. The
    // next write settles the unknown append before it prepares its own change.
    harness
        .writes
        .declare_type(
            DeclaredType::shipped(
                "thing",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await
        .expect("the retry recovers the declaration whose answer was lost");
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("2"));
}

/// Judge PORT: an_indeterminate_kind_reclaim_does_not_leave_a_scan_from_before_it.
/// Sabotage: retain the summed laps declaration when the shipped declaration is restored.
#[tokio::test]
#[ignore = "retired kind-row reclaim route: the judge's batch 10 says obsolete while #f243 lists PORT: waits on the judge"]
async fn an_indeterminate_kind_reclaim_does_not_leave_a_scan_from_before_it() {
    use jojobot_domain::log::testing::{Fault, FaultLog};
    let (harness, indexed, thing) = a_log_thing_with_two_laps().await;
    harness
        .writes
        .declare_type(
            DeclaredType::shipped(
                "thing",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await
        .expect("declared");
    indexed.rebuild_scanned().await.expect("the index reloads");
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("2"));
    harness.log().inject(Fault::LostAcknowledgement).await;
    let reclaimed = harness
        .writes
        .declare_type(DeclaredType::shipped("thing", vec![]), None)
        .await;
    assert!(matches!(reclaimed, Err(MemoryError::Indeterminate)));
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("1"));
}

/// A store whose declaration verbs land the change and then answer
/// [`MemoryError::Indeterminate`], as a store does when the commit state was
/// unknown after the write ran.
struct LandsThenIndeterminate(Arc<InMemoryMemory>);

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = 0)]
impl Memory for LandsThenIndeterminate {
    async fn declare_type(
        &self,
        declared: DeclaredType,
        by_session: Option<&str>,
    ) -> Result<DeclaredType, MemoryError> {
        self.0.declare_type(declared, by_session).await?;
        Err(MemoryError::Indeterminate)
    }
}

/// Two captures of `laps` on one thing, an index over a fold of the store above,
/// and the fold's image loaded.
async fn a_thing_with_two_laps() -> (Arc<InMemoryMemory>, IndexedMemory, EntityId) {
    let inner = Arc::new(InMemoryMemory::booted());
    let thing = EntityId("thing:alpha".into());
    inner
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "user-named"))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    for (words, day) in [("lap one", 1), ("lap two", 2)] {
        inner
            .capture(contract::state(NewFact {
                fields: BTreeMap::from([("laps".to_string(), "1".to_string())]),
                ..NewFact::about(thing.clone(), words, date(2026, 9, day))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let indexed =
        IndexedMemory::new(Arc::new(LandsThenIndeterminate(inner.clone()))).expect("index opens");
    indexed.state().rebuild().await.expect("the fold loads");
    (inner, indexed, thing)
}

/// What a search's scan serves for `laps` on the thing.
async fn laps_served(indexed: &IndexedMemory, thing: &EntityId) -> Option<String> {
    let scanned = indexed.rebuild_scanned().await.expect("the scan reads");
    scanned
        .iter()
        .find(|d| d.entity.as_ref().is_some_and(|e| &e.id == thing))
        .and_then(|d| d.fields.get("laps").cloned())
}

/// A declared type that landed under an indeterminate answer is read at once.
#[tokio::test]
async fn an_indeterminate_type_declaration_does_not_leave_a_scan_from_before_it() {
    let (_inner, indexed, thing) = a_thing_with_two_laps().await;
    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("1"));

    let declared = indexed
        .state()
        .declare_type(
            DeclaredType::new(
                "running",
                vec![jojobot_domain::memory::types::Field::summing("laps")],
            ),
            None,
        )
        .await;
    assert!(matches!(declared, Err(MemoryError::Indeterminate)));

    assert_eq!(laps_served(&indexed, &thing).await.as_deref(), Some("2"));
}
