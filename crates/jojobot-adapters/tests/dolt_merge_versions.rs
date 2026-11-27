//! A live merge's object versions agree between the writer's State and Dolt.

use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::{memory::DoltMemory, migrate};
use jojobot_adapters::fold::Folded;
use jojobot_adapters::testing::{legacy, shared_database, without_stamps};
use jojobot_domain::memory::{
    EntityId, EntityPatch, EntitySnapshot, EntityVersion, FactAddress, FactId, FactPatch,
    FieldAges, Memory, NewEntity, NewFact,
};
use sqlx::Row;

// Read the persisted snapshots independently of the importer and claims State.
// These fixtures keep their handles; only the child's display name changes.
async fn persisted_history(
    pool: &sqlx::MySqlPool,
    entity: &EntityId,
) -> Result<Vec<EntityVersion>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT w.*, e.id AS current_handle, \
         COALESCE(p.id, w.parent) AS parent_handle, \
         COALESCE(m.id, w.merged_into) AS merged_handle \
         FROM entity_write w JOIN entity e ON e.badge = w.badge \
         OR (w.badge IS NULL AND e.id = w.entity) \
         LEFT JOIN entity p ON p.badge = w.parent OR p.id = w.parent \
         LEFT JOIN entity m ON m.badge = w.merged_into OR m.id = w.merged_into \
         WHERE e.id = ? OR e.badge IN \
         (SELECT folded FROM merge_event WHERE ordinal = 0 AND survivor = \
         (SELECT badge FROM entity WHERE id = ?)) \
         ORDER BY w.written_at, w.entity, w.ordinal",
    )
    .bind(entity.as_str())
    .bind(entity.as_str())
    .fetch_all(pool)
    .await?;
    let mut versions = Vec::new();
    for row in rows {
        let text = |key: &str| row.try_get::<Option<String>, _>(key);
        let snapshot = text("name")?
            .map(|name| -> Result<EntitySnapshot, sqlx::Error> {
                Ok(EntitySnapshot {
                    kind: text("kind")?.unwrap_or_default(),
                    name,
                    source: text("source")?.unwrap_or_default(),
                    crm: text("crm")?,
                    parent: text("parent_handle")?.map(EntityId),
                    boot: text("boot")?.unwrap_or_default(),
                    archived_reason: text("archived_reason")?,
                    archived_at: text("archived_at")?,
                    merged_into: text("merged_handle")?.map(EntityId),
                    aliases: text("aliases")?.map_or_else(Vec::new, |raw| {
                        serde_json::from_str(&raw).expect("the fixture aliases decode")
                    }),
                    prose: text("prose")?.unwrap_or_default(),
                })
            })
            .transpose()?;
        versions.push(EntityVersion {
            ordinal: 0,
            thing: EntityId(row.try_get("current_handle")?),
            written_at: text("written_at")?.map(|stamp| stamp.parse().expect("a fixture moment")),
            session: text("session")?,
            snapshot,
        });
    }
    versions.sort_by_key(|version| version.written_at);
    for (ordinal, version) in versions.iter_mut().enumerate() {
        version.ordinal = ordinal + 1;
    }
    Ok(versions)
}

async fn persisted_child_ages(
    pool: &sqlx::MySqlPool,
    child: &EntityId,
) -> Result<FieldAges, sqlx::Error> {
    let history = persisted_history(pool, child).await?;
    let stamps: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT written_at FROM fact_write WHERE entity = (SELECT badge FROM entity WHERE id = ?) \
         UNION ALL SELECT written_at FROM field_write WHERE entity = (SELECT badge FROM entity WHERE id = ?)",
    )
    .bind(child.as_str())
    .bind(child.as_str())
    .fetch_all(pool)
    .await?;
    let newest = history
        .iter()
        .filter_map(|version| version.written_at)
        .chain(
            stamps
                .into_iter()
                .flatten()
                .map(|stamp| stamp.parse().expect("a fixture moment")),
        )
        .max();
    let fields: Vec<(String, String)> = sqlx::query_as(
        "SELECT `key`, written_at FROM field_write WHERE entity = (SELECT badge FROM entity WHERE id = ?)",
    )
    .bind(child.as_str())
    .fetch_all(pool)
    .await?;
    let keys = fields
        .into_iter()
        .map(|(key, stamp)| (key, stamp.parse().expect("a fixture moment")))
        .collect();
    Ok(FieldAges { newest, keys })
}

// The old writer copied the whole current row into each name revision.
async fn seed_name(pool: &sqlx::MySqlPool, handle: &str, name: &str) {
    sqlx::query("UPDATE entity SET name = ? WHERE id = ?")
        .bind(name)
        .bind(handle)
        .execute(pool)
        .await
        .expect("the current historical name");
    sqlx::query(
        "INSERT INTO entity_write (entity, ordinal, written_at, kind, name, source, crm, \
         parent, boot, archived_reason, archived_at, merged_into, aliases, prose, badge) \
         SELECT e.id, (SELECT MAX(w.ordinal) + 1 FROM entity_write w WHERE w.entity = e.id), \
         ?, e.kind, e.name, e.source, e.crm, e.parent, e.boot, e.archived_reason, \
         e.archived_at, e.merged_into, '[]', e.prose, e.badge FROM entity e WHERE e.id = ?",
    )
    .bind(jiff::Timestamp::now().to_string())
    .bind(handle)
    .execute(pool)
    .await
    .expect("the complete historical name revision");
}

async fn merged(label: &str, merge_live: bool) -> (sqlx::MySqlPool, Arc<DoltMemory>, Folded) {
    let pool = shared_database(label).await.expect("a database of its own");
    migrate::run(&pool).await.expect("the schema");
    let store = Arc::new(DoltMemory::open(pool.clone()).journaled());
    let bare = DoltMemory::open(pool.clone());
    for (handle, name) in [
        ("bot:beta", "Beta"),
        ("person:homer", "Homer"),
        ("person:bart", "Bart"),
    ] {
        legacy::seed_entity_rows(
            &pool,
            NewEntity::new(EntityId(handle.into()), name, "fixture"),
        )
        .await
        .expect("the historical entity");
    }
    legacy::seed_entity_rows(
        &pool,
        NewEntity {
            parent: Some(EntityId("person:bart".into())),
            ..NewEntity::new(EntityId("work:gamma".into()), "Gamma", "fixture")
        },
    )
    .await
    .expect("the historical child");
    for (handle, name) in [
        ("person:homer", "Homer alpha"),
        ("person:bart", "Bart beta"),
        ("person:homer", "Homer gamma"),
    ] {
        seed_name(&pool, handle, name).await;
    }
    bare.seed_capture(NewFact::about(
        EntityId("person:bart".into()),
        "before the merge",
        date(2026, 4, 1),
    ))
    .await
    .expect("claim")
    .written()
    .expect("not blocked");
    // Live cases open before the merge. The SQL oracle and the native write
    // then take independent paths from the same pre-merge history.
    let live = if merge_live {
        Some(legacy::writer_over_store(&pool, store.clone()).await)
    } else {
        None
    };
    bare.seed_merge(
        &EntityId("person:bart".into()),
        &EntityId("person:homer".into()),
        Some("filed twice"),
        date(2026, 4, 2),
        &EntityId("bot:beta".into()),
        Some("merge-witness"),
    )
    .await
    .expect("merge");
    bare.seed_capture(NewFact::about(
        EntityId("person:homer".into()),
        "after the merge",
        date(2026, 4, 3),
    ))
    .await
    .expect("claim after merge")
    .written()
    .expect("not blocked");
    let folded = match live {
        Some(folded) => {
            let writes = jojobot_domain::log::claims::Writes::over_log(
                folded.writer().write_port(),
                jojobot_domain::clock::Clock::Real,
            )
            .serialised_by(folded.writer().serial());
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
                .expect("the live merge");
            writes
                .capture(NewFact::about(
                    EntityId("person:homer".into()),
                    "after the merge",
                    date(2026, 4, 3),
                ))
                .await
                .expect("the live claim after the merge")
                .written()
                .expect("accepted");
            folded
        }
        None => legacy::writer_over_store(&pool, store.clone()).await,
    };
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
    let (pool, _store, folded) = merged("merge-versions-live", true).await;
    let expected = persisted_history(&pool, &EntityId("person:homer".into()))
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
    let (pool, _store, folded) = merged("merge-versions-child", true).await;
    let child = EntityId("work:gamma".into());
    let expected = persisted_history(&pool, &child)
        .await
        .expect("child history");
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
            persisted_child_ages(&pool, &child)
                .await
                .expect("child ages")
        ))
    );
}

#[tokio::test]
async fn merge_versions_import_matches_the_same_six_store_versions() {
    let (pool, store, _folded) = merged("merge-versions-import", false).await;
    let read = store.import_rows().await.expect("read the stored rows");
    let events = jojobot_domain::log::claims::import::import(&read.rows).expect("map the rows");
    let state = jojobot_domain::log::claims::State::replay(&events);
    let object = state.resolve("person:homer").expect("the survivor");
    let versions = state.entity_versions_of(object);
    assert_eq!(versions.len(), 6);
    assert_eq!(
        versions,
        persisted_history(&pool, &EntityId("person:homer".into()))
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
    let (pool, store, folded) = merged("merge-versions-import-child", false).await;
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
    sqlx::query("UPDATE entity SET parent = (SELECT badge FROM entity WHERE id = 'person:homer') WHERE id = 'work:gamma'")
        .execute(&pool)
        .await
        .expect("the child's parent as the old edit served it");
    seed_name(&pool, child.as_str(), "Gamma later").await;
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
            persisted_history(&pool, &child)
                .await
                .expect("store history")
        ))
    );
    assert_eq!(
        without_stamps(&format!(
            "{:?}",
            state.field_ages_of(object, &state.declared_types_shared())
        )),
        without_stamps(&format!(
            "{:?}",
            persisted_child_ages(&pool, &child)
                .await
                .expect("store ages")
        ))
    );
}

/// Reads through a folded handle follow the survivor; a scan keeps the empty
/// duplicate document beside that forwarding path.
#[tokio::test]
async fn merge_versions_folded_reads_match_the_store() {
    let (pool, store, folded) = merged("merge-versions-folded-reads", false).await;
    let reads = folded.reads();
    let writes = jojobot_domain::log::claims::Writes::over_log(
        folded.writer().write_port(),
        jojobot_domain::clock::Clock::Real,
    )
    .serialised_by(folded.writer().serial());
    let gone = EntityId("person:bart".into());
    let survivor = EntityId("person:homer".into());
    // Forwarded reads use the survivor's SQL rows; the duplicate keeps its own scan stub.
    let mut differences = Vec::new();
    macro_rules! same {
        (claim_histories) => {{
            let actual = reads.claim_histories(&gone).await.map(|histories| {
                histories.into_iter().collect::<std::collections::BTreeMap<_, _>>()
            });
            let expected = store.claim_histories(&survivor).await.map(|mut histories| {
                // Legacy empty kept lists mean unrecorded on import, not a native empty list.
                for write in histories.values_mut().flatten() {
                    assert_eq!(write.refs, Some(Vec::new()), "the legacy fixture kept no refs");
                    assert_eq!(write.stands_for, Some(Vec::new()), "the legacy fixture kept no claims");
                    write.refs = None;
                    write.stands_for = None;
                }
                histories.into_iter().collect::<std::collections::BTreeMap<_, _>>()
            });
            if actual != expected {
                differences.push(format!("claim_histories: State {actual:?}; store {expected:?}"));
            }
        }};
        (entity_history) => {{
            let actual = reads.entity_history(&gone).await.expect("the State history");
            let expected = persisted_history(&pool, &survivor).await.expect("the SQL history");
            let actual = without_stamps(&format!("{actual:?}"));
            let expected = without_stamps(&format!("{expected:?}"));
            if actual != expected {
                differences.push(format!("entity_history: State {actual}; SQL {expected}"));
            }
        }};
        (scan_entity) => {{
            let actual = reads.scan_entity(&gone).await.expect("the State scan");
            let expected = store.scan_entity(&gone).await.expect("the SQL scan");
            if actual != expected {
                differences.push(format!("scan_entity: State {actual:?}; SQL {expected:?}"));
            }
        }};
        ($method:ident $(, $arg:expr)*) => {{
            let actual = format!("{:?}", reads.$method(&gone $(, $arg)*).await);
            let expected = format!("{:?}", store.$method(&survivor $(, $arg)*).await);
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
    assert_eq!(
        reads.image_field(&gone, "engine_record"),
        Some(Some("merge".into()))
    );
    let duplicate = reads.scan_entity(&gone).await.unwrap().unwrap();
    assert!(duplicate.facts.is_empty());
    assert!(duplicate.fields.is_empty());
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
    // The retained row writer put an edit beside the original, folded home.
    // Import follows its merge map to the address the native write just used.
    sqlx::query(
        "UPDATE fact SET content = 'revised after the merge' \
         WHERE entity = (SELECT badge FROM entity WHERE id = 'person:bart') AND id = 'f1'",
    )
    .execute(&pool)
    .await
    .expect("the current historical claim wording");
    sqlx::query(
        "INSERT INTO fact_write (entity, fact_id, ordinal, content, details, provenance, \
         standing, status, recorded_at, happened_at, happened_through, edge_shape, \
         edge_object, derived_from, derived_from_id, inserted_at, stale_after, \
         written_at, session, refs, stands_for, receipt, app_stamp, bot) \
         SELECT entity, fact_id, ordinal + 1, 'revised after the merge', details, provenance, \
         standing, status, recorded_at, happened_at, happened_through, edge_shape, \
         edge_object, derived_from, derived_from_id, inserted_at, stale_after, ?, \
         NULL, refs, stands_for, receipt, app_stamp, \
         (SELECT badge FROM entity WHERE id = 'bot:beta') FROM fact_write \
         WHERE entity = (SELECT badge FROM entity WHERE id = 'person:bart') AND fact_id = 'f1' \
         ORDER BY ordinal DESC LIMIT 1",
    )
    .bind(jiff::Timestamp::now().to_string())
    .execute(&pool)
    .await
    .expect("the historical moved-claim revision");
    same!(field_ages);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
