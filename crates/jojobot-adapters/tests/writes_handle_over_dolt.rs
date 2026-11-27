//! **The memory writes through the `Writes` handle, over the real store**, read back through
//! the State.
//! The cases left are the sequences the log cases of `ledger_seam` do not assert: a later
//! group beside an earlier claim, an edit then a retract, a merge then the listing.

use jiff::civil::date;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{TestStore, shared_database};
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::{EntityId, EntityKind, FactPatch, FactStatus, NewEntity, NewFact};

/// A store of this case's own, the served handle and the reads of its State.
async fn a_store(label: &str) -> (Writes, Reads) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let store = TestStore::open(&pool).await;
    (store.writes.clone(), store.reads.clone())
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

async fn with_a_person(writes: &Writes, handle: &str, name: &str) -> EntityId {
    let person = id(handle);
    writes
        .add_entity(NewEntity::new(person.clone(), name, "test"))
        .await
        .expect("add")
        .written()
        .expect("an empty board blocks nothing");
    person
}

fn day() -> jiff::civil::Date {
    date(2026, 9, 1)
}

#[tokio::test]
async fn capture_many_after_a_capture_keeps_the_earlier_claim() {
    let (writes, reads) = a_store("writes-handle-capture-many").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    writes
        .capture(NewFact::about(homer.clone(), "keeps bees", day()))
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    // A group is admitted inside the job of the call that sends it, as a verb sends it.
    jojobot_domain::log::claims::job::within(
        jojobot_domain::log::claims::job::test_job(&jojobot_domain::actor::Actor::Operator),
        writes.capture_many(
            vec![
                NewFact::about(homer.clone(), "brews beer", day()),
                NewFact::about(homer.clone(), "plays chess", day()),
            ],
            Default::default(),
        ),
    )
    .await
    .expect("capture_many")
    .written()
    .expect("not blocked");
    let held = reads.recall(&homer).await.expect("recall");
    for what in ["keeps bees", "brews beer", "plays chess"] {
        assert!(
            held.iter().any(|fact| fact.content == what),
            "{what}: {held:?}"
        );
    }
}

#[tokio::test]
async fn update_fact_and_retract_change_the_claim() {
    let (writes, reads) = a_store("writes-handle-update-retract").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    let claim = writes
        .capture(NewFact::about(homer.clone(), "keeps bees", day()))
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let edited = writes
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("keeps goats".into()),
                ..Default::default()
            },
            &homer,
        )
        .await
        .expect("update")
        .written()
        .expect("not blocked");
    assert_eq!(edited.content, "keeps goats");
    writes
        .retract(&claim.address(), Some("a mistake"), day(), &homer, None)
        .await
        .expect("retract");
    let held = reads.recall(&homer).await.expect("recall");
    assert!(
        held.iter()
            .filter(|fact| fact.address() == claim.address())
            .all(|fact| fact.status == FactStatus::Archived),
        "{held:?}"
    );
}

#[tokio::test]
async fn merge_folds_one_thing_into_another() {
    let (writes, reads) = a_store("writes-handle-merge").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    let apu = with_a_person(&writes, "person:apu", "Apu").await;
    let merged = writes
        .merge(&apu, &homer, Some("filed twice"), day(), &homer, None)
        .await
        .expect("merge");
    assert_eq!(merged.survivor.id, homer);
    let listed = reads
        .list_entities(Some(EntityKind::PERSON))
        .await
        .expect("list");
    assert!(
        listed
            .iter()
            .any(|entity| entity.id == apu && entity.merged_into.is_some()),
        "{listed:?}"
    );
}
