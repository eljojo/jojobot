//! **The memory writes through the `Writes` handle, over the real store.** One case per
//! write verb: the verb is written through the handle and read back through the
//! State, so a verb that did not reach the real write path leaves the read empty.
//! The handle forwards to the port today and the bodies move in step 6, so these
//! cases hold the answers the port gave before the move.

use jiff::civil::date;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_adapters::dolt::migrate;
use jojobot_adapters::testing::{TestStore, shared_database};
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::{
    EntityId, EntityKind, EntityPatch, FactPatch, FactStatus, NewEntity, NewFact, types,
};

/// A store of this case's own, the handle over its fold and the reads of its State.
async fn a_store(label: &str) -> (Writes, Reads) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    jojobot_domain::memory::kinds::seed(&DoltMemory::open(pool.clone()))
        .await
        .expect("the kinds are seeded");
    let store = TestStore::open(&pool).await;
    (Writes::over(store.folded.clone()), store.reads.clone())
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
async fn add_entity_with_first_claim_lands_the_thing_and_its_claim() {
    let (writes, reads) = a_store("writes-handle-first-claim").await;
    let homer = id("person:homer");
    writes
        .add_entity_with_first_claim(
            NewEntity::new(homer.clone(), "Homer", "test"),
            NewFact::about(homer.clone(), "keeps bees", day()),
        )
        .await
        .expect("add")
        .written()
        .expect("an empty board blocks nothing");
    let held = reads.recall(&homer).await.expect("recall");
    assert!(
        held.iter().any(|fact| fact.content == "keeps bees"),
        "{held:?}"
    );
}

#[tokio::test]
async fn capture_lands_a_claim() {
    let (writes, reads) = a_store("writes-handle-capture").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    writes
        .capture(NewFact::about(homer.clone(), "brews beer", day()))
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let held = reads.recall(&homer).await.expect("recall");
    assert!(
        held.iter().any(|fact| fact.content == "brews beer"),
        "{held:?}"
    );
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
async fn update_entity_changes_the_name() {
    let (writes, reads) = a_store("writes-handle-update-entity").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    writes
        .update_entity(
            &homer,
            EntityPatch {
                name: Some("Homer Jay".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update")
        .written()
        .expect("not blocked");
    let listed = reads
        .list_entities(Some(EntityKind::PERSON))
        .await
        .expect("list");
    assert!(
        listed
            .iter()
            .any(|entity| entity.id == homer && entity.name == "Homer Jay"),
        "{listed:?}"
    );
}

#[tokio::test]
async fn archive_and_restore_move_a_thing_out_and_back() {
    let (writes, reads) = a_store("writes-handle-archive-restore").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    writes
        .archive_entity(&homer, "no longer here", None)
        .await
        .expect("archive");
    let listed = reads
        .list_entities(Some(EntityKind::PERSON))
        .await
        .expect("list");
    assert!(
        listed
            .iter()
            .find(|entity| entity.id == homer)
            .is_none_or(|entity| entity.archived.is_some()),
        "{listed:?}"
    );
    writes
        .restore_entity(&homer, None, None)
        .await
        .expect("restore");
    let listed = reads
        .list_entities(Some(EntityKind::PERSON))
        .await
        .expect("list");
    assert!(
        listed
            .iter()
            .any(|entity| entity.id == homer && entity.archived.is_none()),
        "{listed:?}"
    );
}

#[tokio::test]
async fn rename_moves_a_thing_to_its_new_handle() {
    let (writes, reads) = a_store("writes-handle-rename").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    let marge = id("person:marge");
    writes
        .rename_entity(&homer, &marge, None, day(), Default::default(), None)
        .await
        .expect("rename")
        .written()
        .expect("not blocked");
    let listed = reads
        .list_entities(Some(EntityKind::PERSON))
        .await
        .expect("list");
    assert!(listed.iter().any(|entity| entity.id == marge), "{listed:?}");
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

#[tokio::test]
async fn set_prose_writes_the_page() {
    let (writes, reads) = a_store("writes-handle-prose").await;
    let homer = with_a_person(&writes, "person:homer", "Homer").await;
    writes
        .set_prose(&homer, "Homer keeps bees.", None)
        .await
        .expect("set_prose");
    let page = reads
        .scan_entity(&homer)
        .await
        .expect("scan")
        .expect("a document");
    assert!(page.prose.contains("keeps bees"), "{}", page.prose);
}

#[tokio::test]
async fn declare_type_keeps_a_type() {
    let (writes, reads) = a_store("writes-handle-declare-type").await;
    let declared = writes
        .declare_type(
            types::DeclaredType::new(
                "pledge",
                vec![types::Field::new("witness", types::ValueType::Text)],
            ),
            None,
        )
        .await
        .expect("declare");
    let held = reads.declared_types().await.expect("types");
    assert!(
        held.iter().any(|held| held.name == declared.name),
        "{held:?}"
    );
}
