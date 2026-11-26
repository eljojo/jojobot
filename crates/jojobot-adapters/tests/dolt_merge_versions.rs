//! A live merge's object versions agree between the writer's State and Dolt.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::{memory::DoltMemory, migrate};
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{TestStore, open_seam, shared_database, without_stamps};
use jojobot_domain::memory::{
    EntityId, EntityPatch, EntityVersion, FactAddress, FactId, FactPatch, FieldAges, Memory,
    NewEntity, NewFact,
};

async fn merged(label: &str) -> (sqlx::MySqlPool, Arc<DoltMemory>, Folded) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
    TestStore::open(&pool).await;
    let folded = Folded::new(store.clone());
    open_seam(&folded.writer(), &pool).await;
    folded.rebuild().await.expect("the State fills");
    let writes = jojobot_domain::log::claims::Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());
    for (handle, name) in [
        ("bot:beta", "Beta"),
        ("person:homer", "Homer"),
        ("person:bart", "Bart"),
    ] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .expect("create")
            .written()
            .expect("not blocked");
    }
    writes
        .add_entity(NewEntity {
            parent: Some(EntityId("person:bart".into())),
            ..NewEntity::new(EntityId("work:gamma".into()), "Gamma", "fixture")
        })
        .await
        .expect("child")
        .written()
        .expect("not blocked");
    for (handle, name) in [
        ("person:homer", "Homer alpha"),
        ("person:bart", "Bart beta"),
        ("person:homer", "Homer gamma"),
    ] {
        writes
            .update_entity(
                &EntityId(handle.into()),
                EntityPatch {
                    name: Some(name.into()),
                    ..Default::default()
                },
            )
            .await
            .expect("revise")
            .written()
            .expect("not blocked");
    }
    writes
        .capture(NewFact::about(
            EntityId("person:bart".into()),
            "before the merge",
            date(2026, 4, 1),
        ))
        .await
        .expect("claim")
        .written()
        .expect("not blocked");
    writes
        .merge(
            &EntityId("person:bart".into()),
            &EntityId("person:homer".into()),
            Some("filed twice"),
            date(2026, 4, 2),
            &EntityId("bot:beta".into()),
            Some("merge-witness"),
        )
        .await
        .expect("merge");
    writes
        .capture(NewFact::about(
            EntityId("person:homer".into()),
            "after the merge",
            date(2026, 4, 3),
        ))
        .await
        .expect("claim after merge")
        .written()
        .expect("not blocked");
    (pool, store, folded)
}

fn from_state(folded: &Folded, handle: &str) -> (Vec<EntityVersion>, FieldAges) {
    let lender = folded.writer().claims_lender().expect("the writer lends");
    let mut answer = None;
    assert!(lender.lend(&mut |state| {
        let object = state.resolve(handle).expect("the object is held");
        answer = Some((
            state.entity_versions_of(object),
            state.field_ages_of(object, &state.declared_types_shared()),
        ));
    }));
    answer.expect("the State answered")
}

/// The six versions include the merge row even after a later survivor claim.
#[tokio::test]
async fn merge_versions_live_history_matches_the_six_store_versions() {
    let (_pool, store, folded) = merged("merge-versions-live").await;
    let expected = store
        .entity_history(&EntityId("person:homer".into()))
        .await
        .expect("store history");
    assert_eq!(expected.len(), 6, "{expected:?}");
    let (actual, _) = from_state(&folded, "person:homer");
    assert_eq!(
        without_stamps(&format!("{actual:?}")),
        without_stamps(&format!("{expected:?}"))
    );
}

/// A moved child's versions and newest change come from the same merge.
#[tokio::test]
async fn merge_versions_live_child_history_and_ages_match_the_store() {
    let (_pool, store, folded) = merged("merge-versions-child").await;
    let child = EntityId("work:gamma".into());
    let expected = store.entity_history(&child).await.expect("child history");
    assert_eq!(expected.len(), 2, "{expected:?}");
    let (versions, ages) = from_state(&folded, "work:gamma");
    assert_eq!(
        without_stamps(&format!("{versions:?}")),
        without_stamps(&format!("{expected:?}"))
    );
    assert_eq!(
        without_stamps(&format!("{ages:?}")),
        without_stamps(&format!(
            "{:?}",
            store.field_ages(&child).await.expect("child ages")
        ))
    );
}

#[tokio::test]
async fn merge_versions_import_matches_the_same_six_store_versions() {
    let (_pool, store, _folded) = merged("merge-versions-import").await;
    let read = store.import_rows().await.expect("read the stored rows");
    let events = jojobot_domain::log::claims::import::import(&read.rows).expect("map the rows");
    let state = jojobot_domain::log::claims::State::replay(&events);
    let object = state.resolve("person:homer").expect("the survivor");
    let versions = state.entity_versions_of(object);
    assert_eq!(versions.len(), 6);
    assert_eq!(
        versions,
        store
            .entity_history(&EntityId("person:homer".into()))
            .await
            .expect("store history")
    );
    let mut applied = jojobot_domain::log::claims::State::default();
    for event in &events {
        applied.apply(event);
    }
    assert_eq!(applied, state);
}

#[tokio::test]
async fn merge_versions_import_keeps_the_childs_historic_snapshot_and_ages() {
    let (_pool, store, folded) = merged("merge-versions-import-child").await;
    let child = EntityId("work:gamma".into());
    let writes = jojobot_domain::log::claims::Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());
    writes
        .update_entity(
            &child,
            EntityPatch {
                name: Some("Gamma later".into()),
                ..Default::default()
            },
        )
        .await
        .expect("later edit")
        .written()
        .expect("accepted");
    let read = store.import_rows().await.expect("read the stored rows");
    let events = jojobot_domain::log::claims::import::import(&read.rows).expect("map the rows");
    let state = jojobot_domain::log::claims::State::replay(&events);
    let object = state.resolve(&child.0).expect("the child");
    let versions = state.entity_versions_of(object);
    assert_eq!(versions.len(), 3);
    assert_eq!(
        versions[1].snapshot.as_ref().expect("move snapshot").name,
        "Gamma"
    );
    assert_eq!(
        without_stamps(&format!("{versions:?}")),
        without_stamps(&format!(
            "{:?}",
            store.entity_history(&child).await.expect("store history")
        ))
    );
    assert_eq!(
        without_stamps(&format!(
            "{:?}",
            state.field_ages_of(object, &state.declared_types_shared())
        )),
        without_stamps(&format!(
            "{:?}",
            store.field_ages(&child).await.expect("store ages")
        ))
    );
}

/// A folded row is still a stored row. Its empty page and its own history do
/// not become the survivor's page merely because address resolution follows it.
#[tokio::test]
async fn merge_versions_folded_reads_match_the_store() {
    let (_pool, store, folded) = merged("merge-versions-folded-reads").await;
    let reads = folded.reads();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());
    let gone = EntityId("person:bart".into());
    let mut differences = Vec::new();
    macro_rules! same {
        ($method:ident $(, $arg:expr)*) => {{
            let actual = format!("{:?}", reads.$method(&gone $(, $arg)*).await);
            let expected = format!("{:?}", store.$method(&gone $(, $arg)*).await);
            let (actual, expected) = if matches!(stringify!($method), "entity_history" | "field_ages") {
                (without_stamps(&actual), without_stamps(&expected))
            } else {
                (actual, expected)
            };
            if actual != expected {
                differences.push(format!("{}: State {actual}; store {expected}", stringify!($method)));
            }
        }};
    }
    same!(recall);
    same!(fields);
    same!(field_ages);
    same!(entity_history);
    same!(claim_histories);
    same!(key_trails);
    same!(backing);
    same!(scan_entity);
    same!(children);
    same!(thought_writers);
    same!(history, "engine_record");
    assert_eq!(folded.image_field(&gone, "engine_record"), Some(None));
    writes
        .update_fact(
            &FactAddress::new(EntityId("person:homer".into()), FactId("f1".into())),
            FactPatch {
                content: Some("revised after the merge".into()),
                ..Default::default()
            },
            &EntityId("bot:beta".into()),
        )
        .await
        .expect("revise the moved claim")
        .written()
        .expect("accepted");
    same!(field_ages);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
